//! The person's machines, as the server last described them, and how they are doing.

use std::collections::HashMap;

use serde::Deserialize;
use sunday_kit::server::Machine;

/// From here on something is worth knowing, and worth a look, in percent.
const HIGH: u8 = 70;
const CRITICAL: u8 = 90;
/// This close to the temperature its maker set as the limit, a sensor is hot.
const NEAR_LIMIT: f64 = 5.0;

#[derive(Debug, Default)]
pub struct Machines {
    /// By name. `None` until the server has sent them.
    list: Option<Vec<Machine>>,
    figures: HashMap<String, Figures>,
    alerts: HashMap<String, Alerts>,
}

/// What a machine said of itself last. What it left out is `None`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Figures {
    /// In percent.
    pub processor: Option<u8>,
    pub memory: Option<u8>,
    /// How full the disk with the system is.
    pub disk: Option<u8>,
    pub temperature: Option<Temperature>,
    pub battery: Option<Battery>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Temperature {
    /// The hottest sensor, in °C.
    pub degrees: i32,
    pub is_hot: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Battery {
    pub percent: u8,
    pub is_charging: bool,
}

/// What the log of a machine's system had lately (compute-agent, pkg/sysalerts/sysalerts.go).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Alerts {
    /// The newest first.
    #[serde(rename = "alerts")]
    list: Option<Vec<Alert>>,
    #[serde(rename = "totalCount")]
    pub count: usize,
    pub has_critical: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Alert {
    pub severity: String,
    pub category: String,
    pub message: String,
    /// How often it was there.
    pub count: usize,
}

impl Alerts {
    pub fn all(&self) -> &[Alert] {
        self.list.as_deref().unwrap_or_default()
    }
}

impl Machines {
    pub fn set(&mut self, mut list: Vec<Machine>) {
        list.sort_by_cached_key(|machine| (machine.name().to_lowercase(), machine.id().to_owned()));
        self.figures.retain(|id, _| list.iter().any(|machine| machine.id() == id));
        self.alerts.retain(|id, _| list.iter().any(|machine| machine.id() == id));
        self.list = Some(list);
    }

    pub fn report(&mut self, machine: String, report: Report) {
        let (figures, alerts) = report.read();
        if let Some(alerts) = alerts {
            self.alerts.insert(machine.clone(), alerts);
        }
        self.figures.insert(machine, figures);
    }

    pub fn alert(&mut self, machine: String, alerts: Alerts) {
        self.alerts.insert(machine, alerts);
    }

    /// Whether the server has sent the list.
    pub fn are_known(&self) -> bool {
        self.list.is_some()
    }

    fn all(&self) -> &[Machine] {
        self.list.as_deref().unwrap_or_default()
    }

    pub fn get(&self, id: &str) -> Option<&Machine> {
        self.all().iter().find(|machine| machine.id() == id)
    }

    pub fn is_empty(&self) -> bool {
        self.all().is_empty()
    }

    /// Those with these letters in their name: first the ones that are there, then the others.
    pub fn found(&self, letters: &str) -> Vec<&Machine> {
        let letters = letters.trim().to_lowercase();
        let mut found: Vec<&Machine> = self.all().iter().filter(|machine| machine.name().to_lowercase().contains(&letters)).collect();
        found.sort_by_key(|machine| !machine.connected);
        found
    }

    /// What a machine that is there said last.
    pub fn figures(&self, machine: &Machine) -> Option<&Figures> {
        self.figures.get(machine.id()).filter(|_| machine.connected)
    }

    pub fn alerts(&self, machine: &Machine) -> Option<&Alerts> {
        self.alerts.get(machine.id()).filter(|alerts| machine.connected && alerts.count > 0)
    }
}

/// How much of something is in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Fine,
    High,
    Critical,
}

pub fn level(percent: u8) -> Level {
    match percent {
        CRITICAL.. => Level::Critical,
        HIGH.. => Level::High,
        _ => Level::Fine,
    }
}

/// The `data` of a `stats` message, as far as it is shown (compute-agent,
/// pkg/telemetry/telemetry.go).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Report {
    cpu: Option<f64>,
    mem: Option<Memory>,
    disk: Option<Vec<Disk>>,
    battery: Option<Batteries>,
    thermal: Option<Vec<Sensor>>,
    alerts: Option<Alerts>,
}

#[derive(Debug, Clone, Deserialize)]
struct Memory {
    used: f64,
    total: f64,
}

#[derive(Debug, Clone, Deserialize)]
struct Disk {
    mount: String,
    capacity: f64,
}

#[derive(Debug, Clone, Deserialize)]
struct Batteries {
    devices: Option<Vec<Device>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Device {
    status: String,
    percent: f64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Sensor {
    temperature: f64,
    sensor_high: f64,
    sensor_critical: f64,
}

impl Report {
    fn read(self) -> (Figures, Option<Alerts>) {
        let percent = |value: f64| value.is_finite().then(|| value.clamp(0.0, 100.0).round() as u8);
        let hottest = self.thermal.unwrap_or_default().into_iter().max_by(|a, b| a.temperature.total_cmp(&b.temperature));
        let disks = self.disk.unwrap_or_default();
        let system = disks.iter().find(|disk| disk.mount == "/" || disk.mount.eq_ignore_ascii_case("C:") || disk.mount.eq_ignore_ascii_case("C:\\"));
        let figures = Figures {
            processor: self.cpu.and_then(percent),
            memory: self.mem.filter(|memory| memory.total > 0.0).and_then(|memory| percent(memory.used / memory.total * 100.0)),
            disk: system.and_then(|disk| percent(disk.capacity)),
            temperature: hottest.map(|sensor| {
                let limit = [sensor.sensor_critical, sensor.sensor_high].into_iter().find(|limit| *limit > 0.0);
                Temperature { degrees: sensor.temperature.round() as i32, is_hot: limit.is_some_and(|limit| sensor.temperature >= limit - NEAR_LIMIT) }
            }),
            battery: self.battery.and_then(|it| it.devices.unwrap_or_default().into_iter().next()).and_then(|device| {
                let is_charging = matches!(device.status.as_str(), "charging" | "full");
                percent(device.percent).map(|percent| Battery { percent, is_charging })
            }),
        };
        (figures, self.alerts)
    }
}

#[cfg(test)]
pub mod tests {
    use serde_json::json;

    use super::*;

    pub fn machine(id: &str, name: &str, connected: bool) -> Machine {
        let json = json!({ "clientId": id, "hostname": name, "connected": connected, "lastPong": 1, "platform": "ubuntu", "pingRttMs": 4 });
        serde_json::from_value(json).expect("a machine")
    }

    fn report(json: serde_json::Value) -> (Figures, Option<Alerts>) {
        serde_json::from_value::<Report>(json).expect("a report").read()
    }

    #[test]
    fn those_that_are_there_come_first() {
        let mut machines = Machines::default();
        assert!(!machines.are_known() && machines.is_empty());
        machines.set(vec![machine("1", "studio", true), machine("2", "Attic", false), machine("3", "Den", true), machine("4", "", true)]);
        let names = |letters: &str| machines.found(letters).iter().map(|it| it.name().to_owned()).collect::<Vec<_>>();
        assert_eq!(names(""), ["4", "Den", "studio", "Attic"]);
        assert_eq!(names(" T"), ["studio", "Attic"]);
    }

    #[test]
    fn figures_are_read() {
        let (figures, alerts) = report(json!({
            "cpu": 12.6, "mem": { "used": 3, "free": 1, "total": 4 },
            "disk": [{ "mount": "/boot", "fsname": "x", "used": 1, "avail": 1, "capacity": 99.0 }, { "mount": "/", "capacity": 91.2 }],
            "battery": { "devices": [{ "id": "BAT0", "status": "discharging", "percent": 40.4 }] },
            "thermal": [{ "sensorKey": "a", "temperature": 40.2, "sensorCritical": 45.0 }, { "temperature": 71.8, "sensorHigh": 80.0, "sensorCritical": 100.0 }],
            "alerts": { "alerts": [{ "id": "1", "ts": "", "severity": "critical", "category": "disk_io", "message": "it broke", "source": "kmsg", "count": 2 }], "since": "", "totalCount": 3, "hasCritical": true, "lastScanTime": "" },
            "load": { "1m": 0.5 },
        }));
        assert_eq!(
            figures,
            Figures {
                processor: Some(13),
                memory: Some(75),
                disk: Some(91),
                temperature: Some(Temperature { degrees: 72, is_hot: false }),
                battery: Some(Battery { percent: 40, is_charging: false }),
            }
        );
        let alert = Alert { severity: "critical".into(), category: "disk_io".into(), message: "it broke".into(), count: 2 };
        assert_eq!(alerts, Some(Alerts { list: Some(vec![alert]), count: 3, has_critical: true }));
        assert!(report(json!({ "thermal": [{ "temperature": 96.0, "sensorHigh": 80.0, "sensorCritical": 100.0 }] })).0.temperature.unwrap().is_hot);
        assert!(report(json!({ "thermal": [{ "temperature": 76.0, "sensorHigh": 80.0 }] })).0.temperature.unwrap().is_hot);
    }

    #[test]
    fn a_full_machine_stands_out() {
        assert_eq!([0, 69, 70, 89, 90, 100].map(level), [Level::Fine, Level::Fine, Level::High, Level::High, Level::Critical, Level::Critical]);
    }

    #[test]
    fn what_a_machine_leaves_out_is_not_made_up() {
        for empty in [json!({}), json!({ "mem": null, "disk": null, "thermal": null, "battery": { "devices": null }, "alerts": null })] {
            assert_eq!(report(empty), (Figures::default(), None));
        }
        assert_eq!(report(json!({ "mem": { "used": 0, "total": 0 } })).0.memory, None);
    }

    #[test]
    fn a_machine_that_is_away_shows_no_old_figures() {
        let mut machines = Machines::default();
        machines.set(vec![machine("1", "den", true)]);
        machines.report("1".into(), serde_json::from_value(json!({ "cpu": 5, "alerts": { "totalCount": 1 } })).unwrap());
        let den = machines.get("1").unwrap();
        assert!(machines.figures(den).is_some() && machines.alerts(den).is_some());
        machines.set(vec![machine("1", "den", false)]);
        let den = machines.get("1").unwrap();
        assert!(machines.figures(den).is_none() && machines.alerts(den).is_none());
        // A machine without alerts has no mark.
        machines.set(vec![machine("1", "den", true)]);
        machines.alert("1".into(), Alerts::default());
        assert_eq!(machines.alerts(machines.get("1").unwrap()), None);
        // Forgotten with the machine.
        machines.set(vec![]);
        assert!(machines.figures.is_empty() && machines.alerts.is_empty());
    }
}
