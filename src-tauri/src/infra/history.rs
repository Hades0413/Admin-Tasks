//! Historial de métricas en SQLite (`~/.local/share/admin-tasks/metrics.db`).
//!
//! El muestreador agrega las muestras de cada minuto y guarda la media; las
//! consultas reagrupan en cubos según el rango pedido.

use std::path::Path;
use std::sync::Mutex;

use rusqlite::{Connection, params};
use serde::Serialize;

use crate::domain::performance::PerformanceSample;
use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPoint {
    pub ts: i64,
    pub cpu: f64,
    pub mem: f64,
    pub net_rx: f64,
    pub net_tx: f64,
    pub disk_read: f64,
    pub disk_write: f64,
    pub gpu: Option<f64>,
    pub gpu_temp: Option<f64>,
}

pub struct HistoryStore {
    conn: Mutex<Connection>,
}

fn db_err(e: rusqlite::Error) -> AppError {
    AppError::Internal(format!("historial: {e}"))
}

impl HistoryStore {
    pub fn open(path: &Path) -> AppResult<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Self::init(Connection::open(path).map_err(db_err)?)
    }

    #[cfg(test)]
    pub fn in_memory() -> AppResult<Self> {
        Self::init(Connection::open_in_memory().map_err(db_err)?)
    }

    fn init(conn: Connection) -> AppResult<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS metrics (
                ts INTEGER PRIMARY KEY,
                cpu REAL NOT NULL, mem REAL NOT NULL,
                net_rx REAL NOT NULL, net_tx REAL NOT NULL,
                disk_read REAL NOT NULL, disk_write REAL NOT NULL,
                gpu REAL, gpu_temp REAL
             );",
        )
        .map_err(db_err)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn lock(&self) -> AppResult<std::sync::MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| AppError::Internal("historial bloqueado".into()))
    }

    pub fn insert(&self, p: &HistoryPoint) -> AppResult<()> {
        self.lock()?
            .execute(
                "INSERT OR REPLACE INTO metrics VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    p.ts,
                    p.cpu,
                    p.mem,
                    p.net_rx,
                    p.net_tx,
                    p.disk_read,
                    p.disk_write,
                    p.gpu,
                    p.gpu_temp
                ],
            )
            .map_err(db_err)?;
        Ok(())
    }

    /// Puntos desde `since` (epoch s) agrupados en cubos de `bucket_secs`.
    pub fn query(&self, since: i64, bucket_secs: i64) -> AppResult<Vec<HistoryPoint>> {
        let bucket = bucket_secs.max(60);
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare(
                "SELECT (ts / ?2) * ?2 AS b, AVG(cpu), AVG(mem), AVG(net_rx), AVG(net_tx),
                        AVG(disk_read), AVG(disk_write), AVG(gpu), MAX(gpu_temp)
                 FROM metrics WHERE ts >= ?1 GROUP BY b ORDER BY b",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![since, bucket], |r| {
                Ok(HistoryPoint {
                    ts: r.get(0)?,
                    cpu: r.get(1)?,
                    mem: r.get(2)?,
                    net_rx: r.get(3)?,
                    net_tx: r.get(4)?,
                    disk_read: r.get(5)?,
                    disk_write: r.get(6)?,
                    gpu: r.get(7)?,
                    gpu_temp: r.get(8)?,
                })
            })
            .map_err(db_err)?;
        rows.collect::<Result<_, _>>().map_err(db_err)
    }

    pub fn prune(&self, older_than: i64) -> AppResult<usize> {
        self.lock()?
            .execute("DELETE FROM metrics WHERE ts < ?1", params![older_than])
            .map_err(db_err)
    }
}

/// Acumula muestras de 1 s y produce la media de cada minuto.
#[derive(Default)]
pub struct MinuteAggregator {
    minute: i64,
    n: f64,
    sum: [f64; 6],
    gpu_sum: f64,
    gpu_n: f64,
    gpu_temp_max: Option<f64>,
}

impl MinuteAggregator {
    /// Añade una muestra; si empieza un minuto nuevo devuelve el punto del anterior.
    pub fn push(&mut self, s: &PerformanceSample) -> Option<HistoryPoint> {
        let minute = (s.timestamp_ms / 60_000) as i64 * 60;
        let flushed = (self.n > 0.0 && minute != self.minute).then(|| self.flush());
        if self.n == 0.0 {
            self.minute = minute;
        }
        let mem = if s.mem_total > 0 {
            s.mem_used as f64 / s.mem_total as f64 * 100.0
        } else {
            0.0
        };
        let vals = [
            f64::from(s.cpu_total),
            mem,
            s.net_rx_bps as f64,
            s.net_tx_bps as f64,
            s.disk_read_bps as f64,
            s.disk_write_bps as f64,
        ];
        for (acc, v) in self.sum.iter_mut().zip(vals) {
            *acc += v;
        }
        self.n += 1.0;
        if let Some(g) = s.gpus.first() {
            if let Some(u) = g.utilization {
                self.gpu_sum += f64::from(u);
                self.gpu_n += 1.0;
            }
            if let Some(t) = g.temperature_c {
                self.gpu_temp_max = Some(
                    self.gpu_temp_max
                        .map_or(f64::from(t), |m| m.max(f64::from(t))),
                );
            }
        }
        flushed
    }

    fn flush(&mut self) -> HistoryPoint {
        let avg = |i: usize| self.sum[i] / self.n;
        let point = HistoryPoint {
            ts: self.minute,
            cpu: avg(0),
            mem: avg(1),
            net_rx: avg(2),
            net_tx: avg(3),
            disk_read: avg(4),
            disk_write: avg(5),
            gpu: (self.gpu_n > 0.0).then_some(self.gpu_sum / self.gpu_n),
            gpu_temp: self.gpu_temp_max,
        };
        *self = Self::default();
        point
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(ms: u64, cpu: f32) -> PerformanceSample {
        PerformanceSample {
            timestamp_ms: ms,
            cpu_total: cpu,
            cpu_per_core: vec![],
            cpu_freq_mhz: 0,
            mem_used: 50,
            mem_total: 100,
            mem_available: 50,
            swap_used: 0,
            swap_total: 0,
            net_rx_bps: 10,
            net_tx_bps: 20,
            disk_read_bps: 0,
            disk_write_bps: 0,
            disks: vec![],
            gpus: vec![],
            load_avg: [0.0; 3],
            uptime_secs: 0,
        }
    }

    #[test]
    fn aggregates_per_minute_and_queries() {
        let mut agg = MinuteAggregator::default();
        assert!(agg.push(&sample(60_000, 10.0)).is_none());
        assert!(agg.push(&sample(61_000, 30.0)).is_none());
        let p = agg.push(&sample(120_000, 99.0)).expect("cambio de minuto");
        assert_eq!((p.ts, p.cpu, p.mem), (60, 20.0, 50.0));

        let store = HistoryStore::in_memory().unwrap();
        store.insert(&p).unwrap();
        store
            .insert(&HistoryPoint {
                ts: 120,
                cpu: 40.0,
                ..p.clone()
            })
            .unwrap();
        let q = store.query(0, 3600).unwrap();
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].cpu, 30.0);
        assert_eq!(store.prune(100).unwrap(), 1);
    }
}
