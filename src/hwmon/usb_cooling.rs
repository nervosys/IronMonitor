//! Native input reports for supported USB cooling controllers.
//!
//! Formats are documented by LibreHardwareMonitor's ARCTIC protocol guide and
//! Aqua Computer readers, and the kernel's aquacomputer_d5next driver.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows as platform;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Model {
    Arctic,
    D5Next,
    Quadro,
    Octo,
}

impl Model {
    fn from_usb_id(vendor: u16, product: u16) -> Option<Self> {
        match (vendor, product) {
            (0x3904, 0xf001) => Some(Self::Arctic),
            (0x0c70, 0xf00e) => Some(Self::D5Next),
            (0x0c70, 0xf00d) => Some(Self::Quadro),
            (0x0c70, 0xf011) => Some(Self::Octo),
            _ => None,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Arctic => "ARCTIC Fan Controller",
            Self::D5Next => "Aquacomputer D5 Next",
            Self::Quadro => "Aquacomputer QUADRO",
            Self::Octo => "Aquacomputer OCTO",
        }
    }

    fn is_status_report(self, report: &[u8]) -> bool {
        report.first() == Some(&1)
            && match self {
                Self::Arctic => report.len() == 32,
                Self::D5Next => report.len() >= 118,
                Self::Quadro => report.len() >= 0xa1,
                Self::Octo => report.len() >= 0xe2,
            }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Quantity {
    Temperature,
    Rpm,
    Duty,
    Voltage,
    Current,
    Power,
}

pub(crate) struct Channel {
    pub(crate) label: String,
    pub(crate) quantity: Quantity,
    pub(crate) value: Result<f64, &'static str>,
}

pub(crate) struct Controller {
    pub(crate) key: String,
    pub(crate) model: Model,
    pub(crate) channels: Vec<Channel>,
}

pub(crate) fn read_controllers() -> Result<Vec<Controller>, String> {
    platform::read_controllers()
}

fn controller(key: String, model: Model, report: Result<Vec<u8>, &'static str>) -> Controller {
    let report = report.as_deref().map_err(|&why| why).and_then(|report| {
        if model.is_status_report(report) {
            Ok(report)
        } else {
            Err("the controller returned an unexpected HID status report")
        }
    });
    let channels = match model {
        Model::Arctic => arctic_channels(report),
        Model::D5Next => d5_next_channels(report),
        Model::Quadro => aqua_fan_controller(report, 0x34, 0x70, 4),
        Model::Octo => aqua_fan_controller(report, 0x3d, 0x7d, 8),
    };
    Controller {
        key,
        model,
        channels,
    }
}

fn arctic_channels(report: Result<&[u8], &'static str>) -> Vec<Channel> {
    let mut channels = Vec::with_capacity(20);
    for index in 0..10 {
        let label = format!("Fan {}", index + 1);
        let offset = 11 + index * 2;
        channels.push(Channel {
            label: label.clone(),
            quantity: Quantity::Rpm,
            value: report
                .map(|bytes| f64::from(u16::from_le_bytes([bytes[offset], bytes[offset + 1]]))),
        });
        channels.push(Channel {
            label,
            quantity: Quantity::Duty,
            value: report.and_then(|bytes| duty(f64::from(bytes[1 + index]))),
        });
    }
    channels
}

fn d5_next_channels(report: Result<&[u8], &'static str>) -> Vec<Channel> {
    use Quantity::*;

    // D5 Next exposes duty in hundredths of a percent in its input report.
    let mut channels: Vec<_> = [
        ("Coolant temperature", Temperature, 0x57, 100.0),
        ("5 V rail", Voltage, 0x39, 100.0),
        ("12 V rail", Voltage, 0x37, 100.0),
        ("Fan", Duty, 0x5f, 100.0),
        ("Pump", Duty, 0x6c, 100.0),
    ]
    .into_iter()
    .map(|(label, quantity, offset, divisor)| {
        aqua_channel(report, label, quantity, offset, divisor)
    })
    .collect();
    channels.extend(aqua_fan(report, "Fan", 0x5f));
    channels.extend(aqua_fan(report, "Pump", 0x6c));
    channels
}

fn aqua_fan_controller(
    report: Result<&[u8], &'static str>,
    temperatures: usize,
    fans: usize,
    count: usize,
) -> Vec<Channel> {
    let mut channels = Vec::with_capacity(4 + count * 4);
    for index in 0..4 {
        let label = format!("Temperature probe {}", index + 1);
        channels.push(aqua_channel(
            report,
            &label,
            Quantity::Temperature,
            temperatures + index * 2,
            100.0,
        ));
    }
    for index in 0..count {
        let label = format!("Fan {}", index + 1);
        channels.extend(aqua_fan(report, &label, fans + index * 13));
    }
    channels
}

fn aqua_fan(report: Result<&[u8], &'static str>, label: &str, offset: usize) -> [Channel; 4] {
    use Quantity::*;

    [
        (Voltage, 2, 100.0),
        (Current, 4, 1000.0),
        (Power, 6, 100.0),
        (Rpm, 8, 1.0),
    ]
    .map(|(quantity, field, divisor)| {
        aqua_channel(report, label, quantity, offset + field, divisor)
    })
}

fn aqua_channel(
    report: Result<&[u8], &'static str>,
    label: &str,
    quantity: Quantity,
    offset: usize,
    divisor: f64,
) -> Channel {
    use Quantity::*;

    Channel {
        label: label.to_string(),
        quantity,
        value: report.and_then(|bytes| {
            let word = [bytes[offset], bytes[offset + 1]];
            let raw = u16::from_be_bytes(word);
            match quantity {
                Temperature if raw == 0x7fff => Err("the temperature probe reports no reading"),
                Duty => duty(f64::from(raw) / divisor),
                _ => Ok(f64::from(raw) / divisor),
            }
        }),
    }
}

fn duty(percent: f64) -> Result<f64, &'static str> {
    if percent <= 100.0 {
        Ok(percent)
    } else {
        Err("the controller reported a duty cycle above 100 percent")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arctic_reads_both_ends_of_the_report_and_preserves_zero() {
        let mut bytes = vec![0; 32];
        bytes[0] = 1;
        bytes[1] = 50;
        bytes[10] = 101;
        bytes[29..31].copy_from_slice(&1234u16.to_le_bytes());
        let parsed = controller("fixture".into(), Model::Arctic, Ok(bytes));
        assert_eq!(parsed.channels.len(), 20);
        assert_eq!(parsed.channels[0].value, Ok(0.0));
        assert_eq!(parsed.channels[1].value, Ok(50.0));
        assert_eq!(parsed.channels[18].value, Ok(1234.0));
        assert!(parsed.channels[19].value.is_err());
    }

    #[test]
    fn d5_next_reads_temperature_and_scaled_big_endian_channels() {
        let mut bytes = vec![0; 158];
        bytes[0] = 1;
        bytes[0x57..0x59].copy_from_slice(&2250u16.to_be_bytes());
        bytes[0x39..0x3b].copy_from_slice(&503u16.to_be_bytes());
        bytes[0x63..0x65].copy_from_slice(&765u16.to_be_bytes());
        bytes[0x74..0x76].copy_from_slice(&3150u16.to_be_bytes());
        let parsed = controller("fixture".into(), Model::D5Next, Ok(bytes.clone()));
        assert_eq!(parsed.channels[0].value, Ok(22.5));
        assert_eq!(parsed.channels[1].value, Ok(5.03));
        assert_eq!(parsed.channels[6].value, Ok(0.765));
        assert_eq!(parsed.channels[12].value, Ok(3150.0));

        bytes[0x57..0x59].copy_from_slice(&0x7fffu16.to_be_bytes());
        let parsed = controller("fixture".into(), Model::D5Next, Ok(bytes));
        assert!(parsed.channels[0].value.is_err());
        assert_eq!(parsed.channels[12].value, Ok(3150.0));
    }

    #[test]
    fn malformed_or_missing_reports_leave_every_channel_unavailable() {
        for model in [Model::Arctic, Model::D5Next, Model::Quadro, Model::Octo] {
            for report in [Ok(vec![1, 2]), Ok(vec![0; 158]), Err("access denied")] {
                let parsed = controller("fixture".into(), model, report);
                assert!(parsed.channels.iter().all(|channel| channel.value.is_err()));
            }
        }
    }

    #[test]
    fn quadro_and_octo_read_their_last_fan_and_temperature_channels() {
        for (model, length, temperature_offset, count) in
            [(Model::Quadro, 0xa1, 0x34, 4), (Model::Octo, 0xe2, 0x3d, 8)]
        {
            let mut bytes = vec![0; length];
            bytes[0] = 1;
            bytes[temperature_offset..temperature_offset + 2]
                .copy_from_slice(&2495u16.to_be_bytes());
            bytes[length - 2..].copy_from_slice(&1480u16.to_be_bytes());
            let parsed = controller("fixture".into(), model, Ok(bytes));
            assert_eq!(parsed.channels.len(), 4 + count * 4);
            assert_eq!(parsed.channels[0].value, Ok(24.95));
            assert_eq!(parsed.channels.last().unwrap().value, Ok(1480.0));
        }
    }
}
