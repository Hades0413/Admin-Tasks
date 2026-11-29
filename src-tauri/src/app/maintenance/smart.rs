//! Resumen legible de la salud S.M.A.R.T. a partir del JSON de `smartctl -j`.

use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SmartSummary {
    pub device: String,
    pub model: Option<String>,
    pub passed: Option<bool>,
    pub temperature_c: Option<i64>,
    pub power_on_hours: Option<i64>,
    pub power_cycles: Option<i64>,
    /// Sectores reasignados (ATA id 5): el disco ya está sustituyendo sectores dañados.
    pub reallocated_sectors: Option<i64>,
    /// Sectores pendientes (ATA id 197): posibles fallos de lectura.
    pub pending_sectors: Option<i64>,
    pub uncorrectable_sectors: Option<i64>,
    /// Desgaste del NVMe (0-100 %, puede superar 100).
    pub percentage_used: Option<i64>,
    pub media_errors: Option<i64>,
    pub available_spare: Option<i64>,
    pub data_written_bytes: Option<u64>,
    /// Veredicto para la UI.
    pub verdict: &'static str,
    pub warnings: Vec<String>,
}

pub fn summarize(device: &str, json: &str) -> SmartSummary {
    let Ok(v) = serde_json::from_str::<Value>(json) else {
        return SmartSummary {
            device: device.into(),
            verdict: "unknown",
            warnings: vec!["Salida de smartctl no válida".into()],
            ..Default::default()
        };
    };
    let i = |p: &str| v.pointer(p).and_then(Value::as_i64);
    let ata_attr = |id: i64| {
        v.pointer("/ata_smart_attributes/table")?
            .as_array()?
            .iter()
            .find(|a| a.get("id").and_then(Value::as_i64) == Some(id))?
            .pointer("/raw/value")?
            .as_i64()
    };

    let mut s = SmartSummary {
        device: device.into(),
        model: v
            .pointer("/model_name")
            .and_then(Value::as_str)
            .map(str::to_owned),
        passed: v.pointer("/smart_status/passed").and_then(Value::as_bool),
        temperature_c: i("/temperature/current"),
        power_on_hours: i("/power_on_time/hours"),
        power_cycles: i("/power_cycle_count"),
        reallocated_sectors: ata_attr(5),
        pending_sectors: ata_attr(197),
        uncorrectable_sectors: ata_attr(198),
        percentage_used: i("/nvme_smart_health_information_log/percentage_used"),
        media_errors: i("/nvme_smart_health_information_log/media_errors"),
        available_spare: i("/nvme_smart_health_information_log/available_spare"),
        data_written_bytes: i("/nvme_smart_health_information_log/data_units_written")
            .and_then(|u| u64::try_from(u).ok())
            .map(|u| u * 512_000),
        verdict: "good",
        warnings: Vec::new(),
    };

    let mut warn = |cond: bool, msg: String, bad: bool| {
        if cond {
            s.warnings.push(msg);
            if bad || s.verdict == "good" {
                s.verdict = if bad { "bad" } else { "warning" };
            }
        }
    };
    warn(
        s.passed == Some(false),
        "El disco reporta FALLO en su autodiagnóstico: haz copia de seguridad YA".into(),
        true,
    );
    warn(
        s.reallocated_sectors.unwrap_or(0) > 0,
        format!(
            "{} sectores reasignados",
            s.reallocated_sectors.unwrap_or(0)
        ),
        false,
    );
    warn(
        s.pending_sectors.unwrap_or(0) > 0,
        format!(
            "{} sectores pendientes de reasignar",
            s.pending_sectors.unwrap_or(0)
        ),
        true,
    );
    warn(
        s.uncorrectable_sectors.unwrap_or(0) > 0,
        format!(
            "{} sectores ilegibles",
            s.uncorrectable_sectors.unwrap_or(0)
        ),
        true,
    );
    warn(
        s.media_errors.unwrap_or(0) > 0,
        format!(
            "{} errores de medio en el NVMe",
            s.media_errors.unwrap_or(0)
        ),
        true,
    );
    warn(
        s.percentage_used.unwrap_or(0) >= 80,
        format!("Desgaste del SSD al {} %", s.percentage_used.unwrap_or(0)),
        false,
    );
    warn(
        s.temperature_c.unwrap_or(0) >= 60,
        format!("Temperatura alta: {} °C", s.temperature_c.unwrap_or(0)),
        false,
    );
    warn(
        s.power_on_hours.unwrap_or(0) > 40_000,
        format!(
            "{} horas encendido (más de 4,5 años)",
            s.power_on_hours.unwrap_or(0)
        ),
        false,
    );
    if s.passed.is_none() && s.warnings.is_empty() {
        s.verdict = "unknown";
    }
    s
}

#[cfg(test)]
mod tests {
    use super::summarize;

    #[test]
    fn healthy_nvme() {
        let json = r#"{"model_name":"KINGSTON","smart_status":{"passed":true},"temperature":{"current":38},
            "power_on_time":{"hours":1200},"nvme_smart_health_information_log":{"percentage_used":3,"media_errors":0,"available_spare":100,"data_units_written":1000}}"#;
        let s = summarize("nvme0n1", json);
        assert_eq!(s.verdict, "good");
        assert_eq!(s.data_written_bytes, Some(512_000_000));
    }

    #[test]
    fn failing_hdd() {
        let json = r#"{"smart_status":{"passed":true},"ata_smart_attributes":{"table":[{"id":5,"raw":{"value":8}},{"id":197,"raw":{"value":2}}]}}"#;
        let s = summarize("sda", json);
        assert_eq!(s.verdict, "bad");
        assert_eq!(s.warnings.len(), 2);
    }
}
