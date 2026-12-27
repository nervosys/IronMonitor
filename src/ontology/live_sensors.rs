//! Per-channel telemetry supplemental to the native CPU, GPU and device summaries.

use std::collections::{BTreeMap, BTreeSet};

use super::resolve::Reading;
use super::{Domain, Entity, EntityKind, Provenance, Unit};

#[derive(Clone, Copy)]
struct Metric {
    field: &'static str,
    unit: Option<Unit>,
}

const METRICS: &[(&str, Metric)] = {
    use Unit::*;
    macro_rules! metric {
        ($kind:literal, $field:literal, $unit:ident) => {
            (
                $kind,
                Metric {
                    field: $field,
                    unit: Some($unit),
                },
            )
        };
    }

    &[
        metric!("Temperature", "temperature", Celsius),
        metric!("Fan", "fan_speed", Rpm),
        metric!("Voltage", "voltage", Volts),
        metric!("Current", "current", Amperes),
        metric!("Power", "power", Watts),
        metric!("Frequency", "frequency", Hertz),
        metric!("Control", "duty", Percent),
        metric!("Energy", "energy", Millijoules),
        metric!("Humidity", "humidity", Percent),
    ]
};

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn metric(kind: &str) -> Option<Metric> {
    METRICS
        .iter()
        .find_map(|(name, metric)| (*name == kind).then_some(*metric))
}

pub(super) fn declare(add: &mut dyn FnMut(Entity)) {
    for (_, metric) in METRICS {
        add(Entity::new(
            &format!("sensors.{{n}}.{}", metric.field),
            Domain::Sensors,
            EntityKind::Measurement,
            metric.unit,
            Provenance::Measured,
            true,
            "Current value read from a native hardware sensor, in the declared unit.",
        ));
    }
    for (name, description) in [
        ("label", "Sensor label from the driver or local provider."),
        (
            "device",
            "Device or chip label from the driver or local provider.",
        ),
    ] {
        add(Entity::new(
            &format!("sensors.{{n}}.{name}"),
            Domain::Sensors,
            EntityKind::Identity,
            Some(Unit::Text),
            Provenance::Measured,
            true,
            description,
        ));
    }
    add(Entity::new(
        "sensors.{n}.source",
        Domain::Sensors,
        EntityKind::Identity,
        Some(Unit::Text),
        Provenance::Specification,
        false,
        "The reader that supplied this channel.",
    ));
    add(Entity::new(
        "sensors.<unreadable>",
        Domain::Sensors,
        EntityKind::Diagnostic,
        None,
        Provenance::Unavailable,
        true,
        "A sensor source or part of its enumeration could not be read.",
    ));
}

struct Sample {
    metric: Metric,
    value: Result<f64, &'static str>,
    label: Option<String>,
    device: Option<String>,
    source: &'static str,
}

#[derive(Default)]
struct Batch {
    samples: BTreeMap<String, Sample>,
    problems: BTreeSet<String>,
}

impl Batch {
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    fn add(&mut self, key: &str, sample: Sample) {
        // Ordering by location and channel keeps `{n}` independent of the order the OS
        // enumerates in. The key itself never leaves this module: a device path carries a
        // per-machine instance id, and reading ids are exported and shown unredacted.
        match self.samples.entry(format!("{}\0{key}", sample.source)) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(sample);
            }
            std::collections::btree_map::Entry::Occupied(mut entry) => {
                entry.get_mut().value = Err("the source reported a duplicate channel identifier");
            }
        }
    }

    fn emit(self, out: &mut Vec<Reading>, absent: &'static str) {
        if !self.problems.is_empty() {
            out.push(Reading::unavailable(
                "sensors.<unreadable>",
                None,
                self.problems.into_iter().collect::<Vec<_>>().join("; "),
            ));
        } else if self.samples.is_empty() {
            out.push(Reading::unavailable("sensors.<none>", None, absent));
        }
        for (index, sample) in self.samples.into_values().enumerate() {
            let base = format!("sensors.{index}");
            let id = format!("{base}.{}", sample.metric.field);
            let value = sample.value.and_then(|v| {
                serde_json::Number::from_f64(v).ok_or("the sensor value is not finite")
            });
            out.push(match value {
                Ok(v) => Reading::measured(id, v.into(), sample.metric.unit),
                Err(why) => Reading::unavailable(id, sample.metric.unit, why),
            });
            for (field, value) in [("label", sample.label), ("device", sample.device)] {
                let id = format!("{base}.{field}");
                out.push(match value {
                    Some(text) => Reading::measured(id, text.into(), Some(Unit::Text)),
                    None => {
                        Reading::unavailable(id, Some(Unit::Text), "the source reported no label")
                    }
                });
            }
            out.push(Reading::spec(
                format!("{base}.source"),
                sample.source.into(),
                Some(Unit::Text),
            ));
        }
    }
}

pub(super) fn resolve(out: &mut Vec<Reading>) {
    let batch = Batch::default();
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    let mut batch = batch;
    #[cfg(target_os = "linux")]
    linux::collect(std::path::Path::new("/sys/class/hwmon"), &mut batch);
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    collect_usb(&mut batch);

    let absent = match std::env::consts::OS {
        "linux" => "the kernel exposed no supported hwmon or USB cooling channels",
        "windows" => {
            "no supported USB cooling controller was reported by accessible HID descriptors"
        }
        _ => "this platform has no generic hwmon or USB cooling reader",
    };
    batch.emit(out, absent);
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn collect_usb(batch: &mut Batch) {
    use crate::hwmon::usb_cooling::{read_controllers, Quantity};

    let controllers = match read_controllers() {
        Ok(controllers) => controllers,
        Err(why) => {
            batch.problems.insert(why);
            return;
        }
    };

    for controller in controllers {
        for channel in controller.channels {
            let kind = match channel.quantity {
                Quantity::Temperature => "Temperature",
                Quantity::Rpm => "Fan",
                Quantity::Duty => "Control",
                Quantity::Voltage => "Voltage",
                Quantity::Current => "Current",
                Quantity::Power => "Power",
            };
            let metric = metric(kind).expect("USB cooling quantities are declared");
            let key = format!(
                "{}/{}/{}/{}",
                controller.key,
                controller.model.name(),
                channel.label,
                metric.field
            );
            batch.add(
                &key,
                Sample {
                    metric,
                    value: channel.value,
                    label: Some(channel.label),
                    device: Some(controller.model.name().to_string()),
                    source: "usb_hid",
                },
            );
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{metric, Batch, Metric, Sample};
    use std::{fs, path::Path};

    pub(super) fn collect(root: &Path, batch: &mut Batch) {
        let chips = match fs::read_dir(root) {
            Ok(chips) => chips,
            Err(error) => {
                batch
                    .problems
                    .insert(format!("Linux hwmon enumeration failed: {error}"));
                return;
            }
        };
        for chip in chips {
            let result = chip.and_then(|entry| collect_chip(&entry.path(), batch));
            if let Err(error) = result {
                batch.problems.insert(format!(
                    "a Linux hwmon device could not be enumerated: {error}"
                ));
            }
        }
    }

    fn collect_chip(path: &Path, batch: &mut Batch) -> std::io::Result<()> {
        let location = path.canonicalize()?;
        // sysfs class symlinks normally end in /hwmon/hwmonN. Use the device
        // path above the volatile hwmon number when there is such a parent.
        let stable_location = location
            .parent()
            .filter(|parent| parent.file_name().is_some_and(|name| name == "hwmon"))
            .and_then(Path::parent)
            .unwrap_or(&location);
        let device = text(&path.join("name"));
        for attribute in fs::read_dir(path)? {
            let attribute = match attribute {
                Ok(entry) => entry,
                Err(error) => {
                    batch.problems.insert(format!(
                        "a Linux hwmon channel could not be enumerated: {error}"
                    ));
                    continue;
                }
            };
            let filename = attribute.file_name();
            let Some((channel, metric, divisor)) = filename.to_str().and_then(channel_info) else {
                continue;
            };
            let label = text(&path.join(format!("{channel}_label")))
                .map(|label| {
                    if filename
                        .to_str()
                        .is_some_and(|name| name.ends_with("_average"))
                    {
                        format!("{label} (average)")
                    } else {
                        label
                    }
                })
                .or_else(|| Some(filename.to_string_lossy().into_owned()));
            let value = if text(&path.join(format!("{channel}_fault"))).as_deref() == Some("1") {
                Err("the hwmon driver reports a channel fault")
            } else {
                fs::read_to_string(attribute.path())
                    .map_err(|_| "the hwmon channel could not be read")
                    .and_then(|v| {
                        v.trim()
                            .parse::<i64>()
                            .map_err(|_| "the hwmon channel did not return an integer")
                    })
                    .map(|v| v as f64 / divisor)
            };
            let key = format!(
                "{}\0{}\0{}",
                stable_location.display(),
                device.as_deref().unwrap_or(""),
                filename.to_string_lossy()
            );
            batch.add(
                &key,
                Sample {
                    metric,
                    value,
                    label,
                    device: device.clone(),
                    source: "linux_hwmon",
                },
            );
        }
        Ok(())
    }

    fn text(path: &Path) -> Option<String> {
        fs::read_to_string(path)
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
    }

    pub(super) fn channel_info(name: &str) -> Option<(&str, Metric, f64)> {
        let (channel, attribute) = name.split_once('_').unwrap_or((name, ""));
        let (family, number) = channel.split_at(channel.find(|c: char| c.is_ascii_digit())?);
        if !number.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let (kind, divisor) = match (family, attribute) {
            ("temp", "input") => ("Temperature", 1000.0),
            ("fan", "input") => ("Fan", 1.0),
            ("in", "input") => ("Voltage", 1000.0),
            ("curr", "input") => ("Current", 1000.0),
            ("power", "input" | "average") => ("Power", 1_000_000.0),
            ("energy", "input") => ("Energy", 1000.0),
            ("humidity", "input") => ("Humidity", 1000.0),
            ("freq", "input") => ("Frequency", 1.0),
            ("pwm", "") => ("Control", 2.55),
            _ => return None,
        };
        Some((channel, metric(kind)?, divisor))
    }
}

#[cfg(test)]
mod tests {
    /// Ids are pushed over OTLP and survive `--redact-identifiers`, so they must be plain
    /// ordinals: neither the device path nor a digest of it may appear. They must also not
    /// depend on the order the OS enumerates in.
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    #[test]
    fn ids_are_ordinals_that_ignore_enumeration_order() {
        use super::{metric, Batch, Sample};
        let rows = |keys: [&str; 2]| {
            let mut batch = Batch::default();
            for key in keys {
                batch.add(
                    key,
                    Sample {
                        metric: metric("Fan").unwrap(),
                        value: Ok(if key.contains("secret-a") { 1.0 } else { 2.0 }),
                        label: None,
                        device: None,
                        source: "fixture",
                    },
                );
            }
            let mut out = Vec::new();
            batch.emit(&mut out, "none");
            out.into_iter()
                .filter(|r| r.id.ends_with(".fan_speed"))
                .map(|r| (r.id, r.value))
                .collect::<Vec<_>>()
        };
        let forward = rows(["secret-a", "secret-b"]);
        assert_eq!(forward, rows(["secret-b", "secret-a"]));
        assert_eq!(forward[0].0, "sensors.0.fan_speed");
        assert_eq!(forward[1].0, "sensors.1.fan_speed");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn hwmon_channel_units_follow_sysfs_abi() {
        use super::{linux, Unit};
        for (name, unit, divisor) in [
            ("curr1_input", Unit::Amperes, 1000.0),
            ("temp12_input", Unit::Celsius, 1000.0),
            ("power3_average", Unit::Watts, 1_000_000.0),
            ("energy1_input", Unit::Millijoules, 1000.0),
            ("fan1_input", Unit::Rpm, 1.0),
        ] {
            let (_, metric, actual_divisor) = linux::channel_info(name).unwrap();
            assert_eq!(metric.unit, Some(unit));
            assert_eq!(actual_divisor, divisor);
        }
        assert!(linux::channel_info("temp1_crit").is_none());
        assert!(linux::channel_info("pwm1_enable").is_none());
    }
}
