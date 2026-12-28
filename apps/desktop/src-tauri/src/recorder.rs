use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::Manager;

use crate::telemetry::{
    now_unix_secs, unix_secs_to_iso8601, RoadType, TelemetryData, VehicleMode, WorkType,
    PORTAL_BASE_URL,
};

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct WorkLogEntry {
    pub seq: u32,
    pub work_type: String,
    pub is_loaded: bool,
    pub road_type: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub duration_sec: u64,
    pub start_x: Option<f64>,
    pub start_y: Option<f64>,
    pub end_x: Option<f64>,
    pub end_y: Option<f64>,
    pub location_name: Option<String>,
    pub distance_km: f64,
    pub cargo_code: Option<String>,
    pub cargo_name: Option<String>,
    pub quantity: Option<f64>,
    pub weight_tons: Option<f64>,
    pub shipper_code: Option<String>,
    pub order_no: Option<String>,
    pub fuel_station_type: Option<String>,
    pub fuel_liters: Option<f64>,
    pub oil_checked: Option<bool>,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TachographEventEntry {
    pub timestamp: String,
    pub game_time: Option<i64>,
    pub event_type: String,
    pub severity: String,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub speed_kmh: Option<f64>,
    pub speed_limit_kmh: Option<f64>,
    pub g_force: Option<f64>,
    pub fine_offence: Option<String>,
    pub fine_amount: Option<f64>,
    pub details: Option<serde_json::Value>,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ActiveWorkTracker {
    pub seq: u32,
    pub work_type: WorkType,
    pub is_loaded: bool,
    pub road_type: RoadType,
    pub started_at_unix: u64,
    pub start_odo: f64,
    pub start_x: f64,
    pub start_z: f64,
    pub location_name: String,
    pub cargo_code: String,
    pub cargo_name: String,
    pub quantity: Option<f64>,
    pub weight_tons: f64,
    pub shipper_code: Option<String>,
    pub order_no: Option<String>,
    pub fuel_station_type: Option<String>,
    pub fuel_liters: Option<f64>,
    pub oil_checked: bool,
}

impl ActiveWorkTracker {
    fn into_work_log_entry(self, ended_at_unix: u64, tel: &TelemetryData) -> WorkLogEntry {
        let duration_sec = ended_at_unix.saturating_sub(self.started_at_unix);
        let dist = (tel.odometer - self.start_odo).max(0.0);
        WorkLogEntry {
            seq: self.seq,
            work_type: self.work_type.as_str().to_string(),
            is_loaded: self.is_loaded,
            road_type: self.road_type.as_str().to_string(),
            started_at: unix_secs_to_iso8601(self.started_at_unix),
            ended_at: Some(unix_secs_to_iso8601(ended_at_unix)),
            duration_sec,
            start_x: Some(self.start_x),
            start_y: Some(self.start_z),
            end_x: Some(tel.x),
            end_y: Some(tel.z),
            location_name: if self.location_name.is_empty() {
                None
            } else {
                Some(self.location_name)
            },
            distance_km: (dist * 100.0).round() / 100.0,
            cargo_code: if self.cargo_code.is_empty() {
                None
            } else {
                Some(self.cargo_code)
            },
            cargo_name: if self.cargo_name.is_empty() {
                None
            } else {
                Some(self.cargo_name)
            },
            quantity: self.quantity,
            weight_tons: if self.weight_tons > 0.0 {
                Some((self.weight_tons * 10.0).round() / 10.0)
            } else {
                None
            },
            shipper_code: self.shipper_code.filter(|s| !s.trim().is_empty()),
            order_no: self.order_no.filter(|s| !s.trim().is_empty()),
            fuel_station_type: self.fuel_station_type.filter(|s| !s.trim().is_empty()),
            fuel_liters: self.fuel_liters.filter(|&v| v > 0.0),
            oil_checked: if self.oil_checked { Some(true) } else { None },
        }
    }
}

pub struct SessionRecorder {
    pub session_id: String,
    pub active: bool,
    pub started_at_unix: u64,
    pub game: String,
    pub server: String,
    pub truck_brand: String,
    pub truck_model: String,
    pub license_plate: String,
    pub source_city: String,
    pub destination_city: String,
    pub cargo_name: String,
    pub cargo_mass: f64,
    pub start_odometer: f64,
    pub start_fuel: f64,
    pub is_smart_auto_mode: bool,
    pub vehicle_mode: VehicleMode,
    pub two_man_mode: bool,
    pub co_driver_id: String,
    pub co_driver_name: String,
    pub daily_inspection_done: bool,
    pub fines_count: u32,
    pub fines_amount: f64,
    pub tolls_amount: f64,
    pub ferry_amount: f64,
    pub alcohol_checks: Vec<serde_json::Value>,
    pub trace_rows: Vec<Vec<serde_json::Value>>,
    pub work_logs: Vec<WorkLogEntry>,
    pub events: Vec<TachographEventEntry>,
    pub current_work: Option<ActiveWorkTracker>,
    last_trace_x: f64,
    last_trace_z: f64,
    last_trace_t: u64,
    last_wal_flushed_trace_len: usize,
}

impl Default for SessionRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionRecorder {
    pub fn new() -> Self {
        Self {
            session_id: String::new(),
            active: false,
            started_at_unix: 0,
            game: "ets2".to_string(),
            server: String::new(),
            truck_brand: String::new(),
            truck_model: String::new(),
            license_plate: String::new(),
            source_city: String::new(),
            destination_city: String::new(),
            cargo_name: String::new(),
            cargo_mass: 0.0,
            start_odometer: 0.0,
            start_fuel: 0.0,
            is_smart_auto_mode: true,
            vehicle_mode: VehicleMode::Truck,
            two_man_mode: false,
            co_driver_id: String::new(),
            co_driver_name: String::new(),
            daily_inspection_done: false,
            fines_count: 0,
            fines_amount: 0.0,
            tolls_amount: 0.0,
            ferry_amount: 0.0,
            alcohol_checks: Vec::new(),
            trace_rows: Vec::new(),
            work_logs: Vec::new(),
            events: Vec::new(),
            current_work: None,
            last_trace_x: 0.0,
            last_trace_z: 0.0,
            last_trace_t: 0,
            last_wal_flushed_trace_len: 0,
        }
    }

    pub fn begin_session(
        &mut self,
        app: &tauri::AppHandle,
        tel: &TelemetryData,
        work_type: WorkType,
        road_type: RoadType,
        is_loaded: bool,
        is_smart_auto_mode: bool,
        vehicle_mode: VehicleMode,
    ) -> String {
        let now = now_unix_secs();
        let rand_suffix = rand::random::<u32>() % 10000;
        let sid = format!("tacho_{}_{}", now, rand_suffix);

        self.session_id = sid.clone();
        self.active = true;
        self.started_at_unix = now;
        self.game = if tel.game.trim().is_empty() {
            "ets2".to_string()
        } else {
            tel.game.trim().to_lowercase()
        };
        self.server = tel.server.clone();
        self.truck_brand = tel.truck_brand.clone();
        self.truck_model = tel.truck_name.clone();
        self.license_plate = tel.license_plate.clone();
        self.source_city = tel.source_city.clone();
        self.destination_city = tel.destination_city.clone();
        self.cargo_name = tel.cargo_name.clone();
        self.cargo_mass = tel.cargo_mass;
        self.start_odometer = tel.odometer;
        self.start_fuel = tel.fuel;
        self.is_smart_auto_mode = is_smart_auto_mode;
        self.vehicle_mode = vehicle_mode.clone();
        self.fines_count = 0;
        self.fines_amount = 0.0;
        self.tolls_amount = 0.0;
        self.ferry_amount = 0.0;
        self.alcohol_checks.clear();
        self.trace_rows.clear();
        self.work_logs.clear();
        self.events.clear();
        self.last_trace_t = 0;
        self.last_wal_flushed_trace_len = 0;

        let tracker = ActiveWorkTracker {
            seq: 1,
            work_type,
            is_loaded,
            road_type,
            started_at_unix: now,
            start_odo: tel.odometer,
            start_x: tel.x,
            start_z: tel.z,
            location_name: tel.source_city.clone(),
            cargo_code: tel.cargo_id.clone(),
            cargo_name: tel.cargo_name.clone(),
            quantity: None,
            weight_tons: tel.cargo_mass / 1000.0,
            shipper_code: None,
            order_no: None,
            fuel_station_type: None,
            fuel_liters: None,
            oil_checked: false,
        };
        self.current_work = Some(tracker.clone());

        self.append_wal_line(
            app,
            &serde_json::json!({
                "kind": "session_start",
                "sessionId": sid,
                "startedAt": unix_secs_to_iso8601(now),
                "startedAtUnix": now,
                "game": self.game,
                "server": self.server,
                "truckBrand": self.truck_brand,
                "truckModel": self.truck_model,
                "licensePlate": self.license_plate,
                "startOdometer": self.start_odometer,
                "startFuel": self.start_fuel,
                "isSmartAutoMode": self.is_smart_auto_mode,
                "vehicleMode": self.vehicle_mode.as_str(),
            }),
        );
        self.append_wal_line(
            app,
            &serde_json::json!({
                "kind": "current_work_start",
                "tracker": tracker,
            }),
        );

        sid
    }

    pub fn update_metadata_from_telemetry(&mut self, tel: &TelemetryData) {
        if !self.active {
            return;
        }
        if !tel.game.trim().is_empty() {
            self.game = tel.game.trim().to_lowercase();
        }
        if !tel.server.trim().is_empty() {
            self.server = tel.server.trim().to_string();
        }
        if !tel.truck_brand.is_empty() {
            self.truck_brand = tel.truck_brand.clone();
        }
        if !tel.truck_name.is_empty() {
            self.truck_model = tel.truck_name.clone();
        }
        if !tel.license_plate.is_empty() {
            self.license_plate = tel.license_plate.clone();
        }
        if !tel.source_city.is_empty() && self.source_city.is_empty() {
            self.source_city = tel.source_city.clone();
        }
        if !tel.destination_city.is_empty() {
            self.destination_city = tel.destination_city.clone();
        }
        if !tel.cargo_name.is_empty() {
            self.cargo_name = tel.cargo_name.clone();
            self.cargo_mass = tel.cargo_mass;
        }
    }

    pub fn switch_work_log(
        &mut self,
        app: &tauri::AppHandle,
        tel: &TelemetryData,
        next_type: WorkType,
        is_loaded: bool,
        road_type: RoadType,
    ) {
        if !self.active {
            return;
        }
        let now = now_unix_secs();
        let next_seq = if let Some(prev) = self.current_work.take() {
            let next = prev.seq + 1;
            let entry = prev.into_work_log_entry(now, tel);
            self.work_logs.push(entry.clone());
            self.append_wal_line(app, &serde_json::json!({ "kind": "work_log", "entry": entry }));
            next
        } else {
            (self.work_logs.len() as u32) + 1
        };

        let tracker = ActiveWorkTracker {
            seq: next_seq,
            work_type: next_type,
            is_loaded,
            road_type,
            started_at_unix: now,
            start_odo: tel.odometer,
            start_x: tel.x,
            start_z: tel.z,
            location_name: if !tel.destination_city.is_empty() && !is_loaded {
                tel.destination_city.clone()
            } else {
                tel.source_city.clone()
            },
            cargo_code: tel.cargo_id.clone(),
            cargo_name: tel.cargo_name.clone(),
            quantity: None,
            weight_tons: tel.cargo_mass / 1000.0,
            shipper_code: None,
            order_no: None,
            fuel_station_type: None,
            fuel_liters: None,
            oil_checked: false,
        };
        self.current_work = Some(tracker.clone());
        self.append_wal_line(
            app,
            &serde_json::json!({ "kind": "current_work_start", "tracker": tracker }),
        );
    }

    pub fn record_fuel_entry(
        &mut self,
        app: &tauri::AppHandle,
        tel: &TelemetryData,
        station_type: &str,
        liters: f64,
        oil_checked: bool,
    ) {
        if let Some(cur) = self.current_work.as_mut() {
            if !station_type.trim().is_empty() {
                cur.fuel_station_type = Some(station_type.trim().to_string());
            }
            if liters.is_finite() && liters > 0.0 {
                cur.fuel_liters = Some((liters * 100.0).round() / 100.0);
            }
            if oil_checked {
                cur.oil_checked = true;
            }
            let cur_clone = cur.clone();
            self.append_wal_line(
                app,
                &serde_json::json!({ "kind": "current_work_start", "tracker": cur_clone }),
            );
        }
        self.push_event(
            app,
            TachographEventEntry {
                timestamp: unix_secs_to_iso8601(now_unix_secs()),
                game_time: Some(tel.game_time),
                event_type: if oil_checked && liters <= 0.0 {
                    "oil_check".to_string()
                } else {
                    "fuel_entry".to_string()
                },
                severity: "info".to_string(),
                x: Some(tel.x),
                y: Some(tel.z),
                speed_kmh: Some(tel.speed.abs()),
                speed_limit_kmh: None,
                g_force: None,
                fine_offence: None,
                fine_amount: None,
                details: Some(serde_json::json!({
                    "fuelStationType": station_type.trim(),
                    "fuelLiters": if liters > 0.0 { Some((liters * 100.0).round() / 100.0) } else { None },
                    "oilChecked": oil_checked,
                })),
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_cargo_detail(
        &mut self,
        app: &tauri::AppHandle,
        tel: &TelemetryData,
        cargo_code: &str,
        cargo_name: &str,
        quantity: Option<f64>,
        weight_tons: Option<f64>,
        shipper_code: Option<&str>,
        order_no: Option<&str>,
    ) {
        if let Some(cur) = self.current_work.as_mut() {
            if !cargo_code.trim().is_empty() {
                cur.cargo_code = cargo_code.trim().to_string();
            }
            if !cargo_name.trim().is_empty() {
                cur.cargo_name = cargo_name.trim().to_string();
            }
            if let Some(q) = quantity.filter(|v| v.is_finite() && *v >= 0.0) {
                cur.quantity = Some((q * 100.0).round() / 100.0);
            }
            if let Some(t) = weight_tons.filter(|v| v.is_finite() && *v >= 0.0) {
                cur.weight_tons = (t * 100.0).round() / 100.0;
            }
            if let Some(sc) = shipper_code.map(str::trim).filter(|s| !s.is_empty()) {
                cur.shipper_code = Some(sc.to_string());
            }
            if let Some(on) = order_no.map(str::trim).filter(|s| !s.is_empty()) {
                cur.order_no = Some(on.to_string());
            }
            let cur_clone = cur.clone();
            self.append_wal_line(
                app,
                &serde_json::json!({ "kind": "current_work_start", "tracker": cur_clone }),
            );
        }
        if !cargo_name.trim().is_empty() {
            self.cargo_name = cargo_name.trim().to_string();
        }
        if let Some(t) = weight_tons.filter(|v| v.is_finite() && *v >= 0.0) {
            self.cargo_mass = t * 1000.0;
        }
        self.push_event(
            app,
            TachographEventEntry {
                timestamp: unix_secs_to_iso8601(now_unix_secs()),
                game_time: Some(tel.game_time),
                event_type: "cargo_detail".to_string(),
                severity: "info".to_string(),
                x: Some(tel.x),
                y: Some(tel.z),
                speed_kmh: Some(tel.speed.abs()),
                speed_limit_kmh: None,
                g_force: None,
                fine_offence: None,
                fine_amount: None,
                details: Some(serde_json::json!({
                    "cargoCode": cargo_code.trim(),
                    "cargoName": cargo_name.trim(),
                    "quantity": quantity,
                    "weightTons": weight_tons,
                    "shipperCode": shipper_code,
                    "orderNo": order_no,
                })),
            },
        );
    }

    pub fn record_fine(
        &mut self,
        app: &tauri::AppHandle,
        tel: &TelemetryData,
        offence: &str,
        amount: f64,
    ) {
        let safe_amt = if amount.is_finite() && amount > 0.0 {
            amount
        } else {
            0.0
        };
        self.fines_count = self.fines_count.saturating_add(1);
        self.fines_amount += safe_amt;
        self.append_wal_line(
            app,
            &serde_json::json!({
                "kind": "cost_totals",
                "finesCount": self.fines_count,
                "finesAmount": self.fines_amount,
                "tollsAmount": self.tolls_amount,
                "ferryAmount": self.ferry_amount,
            }),
        );
        self.push_event(
            app,
            TachographEventEntry {
                timestamp: unix_secs_to_iso8601(now_unix_secs()),
                game_time: Some(tel.game_time),
                event_type: "fine".to_string(),
                severity: "warning".to_string(),
                x: Some(tel.x),
                y: Some(tel.z),
                speed_kmh: Some(tel.speed.abs()),
                speed_limit_kmh: if tel.speed_limit > 0.0 {
                    Some(tel.speed_limit)
                } else {
                    None
                },
                g_force: None,
                fine_offence: Some(offence.to_string()),
                fine_amount: Some(safe_amt),
                details: Some(serde_json::json!({ "offence": offence, "amount": safe_amt })),
            },
        );
    }

    pub fn record_toll(&mut self, app: &tauri::AppHandle, tel: &TelemetryData, amount: f64) {
        let safe_amt = if amount.is_finite() && amount > 0.0 {
            amount
        } else {
            0.0
        };
        self.tolls_amount += safe_amt;
        self.append_wal_line(
            app,
            &serde_json::json!({
                "kind": "cost_totals",
                "finesCount": self.fines_count,
                "finesAmount": self.fines_amount,
                "tollsAmount": self.tolls_amount,
                "ferryAmount": self.ferry_amount,
            }),
        );
        self.push_event(
            app,
            TachographEventEntry {
                timestamp: unix_secs_to_iso8601(now_unix_secs()),
                game_time: Some(tel.game_time),
                event_type: "toll".to_string(),
                severity: "info".to_string(),
                x: Some(tel.x),
                y: Some(tel.z),
                speed_kmh: Some(tel.speed.abs()),
                speed_limit_kmh: None,
                g_force: None,
                fine_offence: None,
                fine_amount: Some(safe_amt),
                details: Some(serde_json::json!({ "amount": safe_amt })),
            },
        );
    }

    pub fn record_ferry_cost(&mut self, app: &tauri::AppHandle, _tel: &TelemetryData, amount: f64) {
        let safe_amt = if amount.is_finite() && amount > 0.0 {
            amount
        } else {
            0.0
        };
        self.ferry_amount += safe_amt;
        self.append_wal_line(
            app,
            &serde_json::json!({
                "kind": "cost_totals",
                "finesCount": self.fines_count,
                "finesAmount": self.fines_amount,
                "tollsAmount": self.tolls_amount,
                "ferryAmount": self.ferry_amount,
            }),
        );
    }

    pub fn record_daily_inspection(
        &mut self,
        app: &tauri::AppHandle,
        tel: &TelemetryData,
        items: &[String],
    ) {
        self.daily_inspection_done = true;
        self.push_event(
            app,
            TachographEventEntry {
                timestamp: unix_secs_to_iso8601(now_unix_secs()),
                game_time: Some(tel.game_time),
                event_type: "daily_inspection".to_string(),
                severity: "info".to_string(),
                x: Some(tel.x),
                y: Some(tel.z),
                speed_kmh: Some(tel.speed.abs()),
                speed_limit_kmh: None,
                g_force: None,
                fine_offence: None,
                fine_amount: None,
                details: Some(serde_json::json!({ "items": items, "count": items.len() })),
            },
        );
    }

    pub fn record_alcohol_check(
        &mut self,
        app: &tauri::AppHandle,
        tel: &TelemetryData,
        timing: &str,
        mg_l: f64,
        passed: bool,
        device_name: Option<&str>,
    ) {
        let ts = unix_secs_to_iso8601(now_unix_secs());
        let record = serde_json::json!({
            "timestamp": ts,
            "timing": timing,
            "mgL": (mg_l * 1000.0).round() / 1000.0,
            "passed": passed,
            "deviceName": device_name.unwrap_or("virtual"),
        });
        self.alcohol_checks.push(record.clone());
        self.push_event(
            app,
            TachographEventEntry {
                timestamp: ts,
                game_time: Some(tel.game_time),
                event_type: "alcohol_check".to_string(),
                severity: if passed {
                    "info".to_string()
                } else {
                    "critical".to_string()
                },
                x: Some(tel.x),
                y: Some(tel.z),
                speed_kmh: Some(tel.speed.abs()),
                speed_limit_kmh: None,
                g_force: None,
                fine_offence: None,
                fine_amount: None,
                details: Some(record),
            },
        );
    }

    pub fn push_event(&mut self, app: &tauri::AppHandle, event: TachographEventEntry) {
        if !self.active {
            return;
        }
        if self.events.len() < 2000 {
            self.events.push(event.clone());
            self.append_wal_line(app, &serde_json::json!({ "kind": "event", "event": event }));
        }
    }

    /// Adaptive 1Hz sampling: records every 1s when moving, or every 30s when parked/stationary.
    pub fn maybe_record_trace_sample(
        &mut self,
        tel: &TelemetryData,
        work_type: &WorkType,
        g_lat: f64,
        g_vert: f64,
        g_long: f64,
    ) {
        if !self.active || tel.paused {
            return;
        }
        let now = now_unix_secs();
        let moved_sq =
            (tel.x - self.last_trace_x).powi(2) + (tel.z - self.last_trace_z).powi(2);
        let is_stationary = tel.speed.abs() < 0.8 && moved_sq < 0.25;

        if is_stationary && self.last_trace_t > 0 && now.saturating_sub(self.last_trace_t) < 30 {
            return;
        }
        if !self.trace_rows.is_empty() && now <= self.last_trace_t {
            return;
        }

        self.last_trace_x = tel.x;
        self.last_trace_z = tel.z;
        self.last_trace_t = now;

        let t_rel = now.saturating_sub(self.started_at_unix);
        let st_code = match work_type {
            WorkType::Driving | WorkType::BusDeadhead => 1,
            WorkType::Loading | WorkType::LoadArrive | WorkType::BusBoarding => 2,
            WorkType::Unloading | WorkType::UnloadArrive => 3,
            WorkType::Rest | WorkType::Break => 4,
            WorkType::Ferry | WorkType::Train => 5,
            WorkType::Refuel => 6,
            WorkType::Wash => 7,
            _ => 0,
        };

        let r2 = |v: f64| (v * 100.0).round() / 100.0;
        let r3 = |v: f64| (v * 1000.0).round() / 1000.0;

        self.trace_rows.push(vec![
            serde_json::json!(t_rel),
            serde_json::json!(r2(tel.x)),
            serde_json::json!(r2(tel.z)),
            serde_json::json!(r2(tel.y)),
            serde_json::json!((tel.speed.abs() * 10.0).round() / 10.0),
            if tel.speed_limit > 0.0 {
                serde_json::json!(tel.speed_limit.round())
            } else {
                serde_json::Value::Null
            },
            serde_json::json!(tel.engine_rpm.round()),
            serde_json::json!(tel.gear),
            serde_json::json!(r3(g_lat)),
            serde_json::json!(r3(g_vert)),
            serde_json::json!(r3(g_long)),
            serde_json::json!(r2(tel.fuel)),
            serde_json::json!(st_code),
        ]);
    }

    pub fn flush_trace_batch_if_needed(&mut self, app: &tauri::AppHandle) {
        if !self.active {
            return;
        }
        if self.trace_rows.len().saturating_sub(self.last_wal_flushed_trace_len) >= 30 {
            let batch: Vec<_> = self.trace_rows[self.last_wal_flushed_trace_len..].to_vec();
            self.last_wal_flushed_trace_len = self.trace_rows.len();
            self.append_wal_line(
                app,
                &serde_json::json!({ "kind": "trace_batch", "rows": batch }),
            );
        }
    }

    pub fn finalize_payload(
        &mut self,
        app: &tauri::AppHandle,
        token: &str,
        tel: &TelemetryData,
        analyzer_summary: serde_json::Value,
    ) -> Result<PathBuf, String> {
        let ended_at_unix = now_unix_secs();
        // Close trailing work log row preserving fuel/cargo detail fields
        if let Some(last_work) = self.current_work.take() {
            self.work_logs
                .push(last_work.into_work_log_entry(ended_at_unix, tel));
        }

        let driven_km = (tel.odometer - self.start_odometer).max(0.0);
        let fuel_used_l = (self.start_fuel - tel.fuel).max(0.0);
        let avg_l_100 = if driven_km > 1.0 && fuel_used_l > 0.0 {
            (fuel_used_l / driven_km) * 100.0
        } else {
            0.0
        };

        let mut payload = analyzer_summary;
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("token".to_string(), serde_json::json!(token));
            obj.insert("game".to_string(), serde_json::json!(self.game));
            obj.insert("server".to_string(), serde_json::json!(self.server));
            obj.insert(
                "vehicleMode".to_string(),
                serde_json::json!(self.vehicle_mode.as_str()),
            );
            obj.insert(
                "twoManMode".to_string(),
                serde_json::json!(self.two_man_mode),
            );
            obj.insert(
                "coDriverId".to_string(),
                serde_json::json!(self.co_driver_id),
            );
            obj.insert(
                "coDriverName".to_string(),
                serde_json::json!(self.co_driver_name),
            );
            obj.insert(
                "dailyInspectionDone".to_string(),
                serde_json::json!(self.daily_inspection_done),
            );
            obj.insert(
                "finesCount".to_string(),
                serde_json::json!(self.fines_count),
            );
            obj.insert(
                "finesAmount".to_string(),
                serde_json::json!((self.fines_amount * 100.0).round() / 100.0),
            );
            obj.insert(
                "tollsAmount".to_string(),
                serde_json::json!((self.tolls_amount * 100.0).round() / 100.0),
            );
            obj.insert(
                "ferryAmount".to_string(),
                serde_json::json!((self.ferry_amount * 100.0).round() / 100.0),
            );
            obj.insert(
                "alcoholChecks".to_string(),
                serde_json::json!(self.alcohol_checks),
            );
            obj.insert(
                "truckBrand".to_string(),
                serde_json::json!(self.truck_brand),
            );
            obj.insert(
                "truckModel".to_string(),
                serde_json::json!(self.truck_model),
            );
            obj.insert(
                "licensePlate".to_string(),
                serde_json::json!(self.license_plate),
            );
            obj.insert("sourceCity".to_string(), serde_json::json!(self.source_city));
            obj.insert(
                "destinationCity".to_string(),
                serde_json::json!(self.destination_city),
            );
            obj.insert("cargoName".to_string(), serde_json::json!(self.cargo_name));
            obj.insert("cargoMass".to_string(), serde_json::json!(self.cargo_mass));
            obj.insert(
                "startOdometer".to_string(),
                serde_json::json!(self.start_odometer),
            );
            obj.insert("endOdometer".to_string(), serde_json::json!(tel.odometer));
            obj.insert(
                "distanceDriven".to_string(),
                serde_json::json!((driven_km * 100.0).round() / 100.0),
            );
            obj.insert("fuelUsedL".to_string(), serde_json::json!((fuel_used_l * 100.0).round() / 100.0));
            obj.insert("avgFuelL100km".to_string(), serde_json::json!((avg_l_100 * 100.0).round() / 100.0));
            obj.insert(
                "startedAt".to_string(),
                serde_json::json!(unix_secs_to_iso8601(self.started_at_unix)),
            );
            obj.insert(
                "endedAt".to_string(),
                serde_json::json!(unix_secs_to_iso8601(ended_at_unix)),
            );
            obj.insert(
                "isSmartAutoMode".to_string(),
                serde_json::json!(self.is_smart_auto_mode),
            );
            obj.insert("workLogs".to_string(), serde_json::json!(self.work_logs));
            obj.insert("events".to_string(), serde_json::json!(self.events));
            obj.insert(
                "trace".to_string(),
                serde_json::json!({
                    "version": 1,
                    "columns": ["t","x","z","alt","spd","lim","rpm","gear","gx","gy","gz","fuel","st"],
                    "rows": self.trace_rows,
                }),
            );
        }

        let queue_dir = get_queue_dir(app);
        let file_name = if self.session_id.is_empty() {
            format!("tacho_{}.json.gz", ended_at_unix)
        } else {
            format!("{}.json.gz", self.session_id)
        };
        let final_path = queue_dir.join(&file_name);
        let tmp_path = queue_dir.join(format!("{}.tmp", file_name));

        let raw_bytes = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
        {
            let f = fs::File::create(&tmp_path).map_err(|e| e.to_string())?;
            let mut encoder = GzEncoder::new(f, Compression::default());
            encoder.write_all(&raw_bytes).map_err(|e| e.to_string())?;
            encoder.finish().map_err(|e| e.to_string())?;
        }
        fs::rename(&tmp_path, &final_path).map_err(|e| e.to_string())?;

        // Reset session & WAL
        self.clear_wal(app);
        self.active = false;
        self.session_id.clear();
        self.trace_rows.clear();
        self.work_logs.clear();
        self.events.clear();
        self.alcohol_checks.clear();
        self.last_wal_flushed_trace_len = 0;

        Ok(final_path)
    }

    fn append_wal_line(&self, app: &tauri::AppHandle, val: &serde_json::Value) {
        let wal_path = get_wal_dir(app).join("active_session.jsonl");
        append_wal_line_to_path(&wal_path, val);
    }

    fn clear_wal(&self, app: &tauri::AppHandle) {
        let wal_path = get_wal_dir(app).join("active_session.jsonl");
        if wal_path.exists() {
            if let Err(e) = fs::remove_file(&wal_path) {
                eprintln!("Failed to delete WAL file {}: {}", wal_path.display(), e);
            }
        }
    }

    pub fn recover_wal_on_startup(&mut self, app: &tauri::AppHandle) {
    let wal_path = get_wal_dir(app).join("active_session.jsonl");
    if !wal_path.exists() {
        return;
    }
        let wal_path = get_wal_dir(app).join("active_session.jsonl");
        self.recover_wal_from_path(&wal_path);
    }

    pub fn recover_wal_from_path(&mut self, wal_path: &Path) {
        let Ok(content) = fs::read_to_string(wal_path) else {
            return;
        };
        let mut recovered_sid = String::new();
        let mut recovered_started_at = 0u64;
        let mut recovered_game = "ets2".to_string();
        let mut recovered_server = String::new();
        let mut recovered_brand = String::new();
        let mut recovered_model = String::new();
        let mut recovered_plate = String::new();
        let mut recovered_start_odo = 0.0f64;
        let mut recovered_start_fuel = 0.0f64;
        let mut recovered_smart = true;
        let mut recovered_mode = VehicleMode::Truck;
        let mut recovered_logs = Vec::new();
        let mut recovered_events = Vec::new();
        let mut recovered_trace = Vec::new();
        let mut recovered_current: Option<ActiveWorkTracker> = None;
        let mut recovered_fines_count = 0u32;
        let mut recovered_fines_amount = 0.0f64;
        let mut recovered_tolls_amount = 0.0f64;
        let mut recovered_ferry_amount = 0.0f64;

        for line in content.lines() {
            let Ok(val) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            match val.get("kind").and_then(|v| v.as_str()).unwrap_or("") {
                "session_start" => {
                    if let Some(sid) = val.get("sessionId").and_then(|v| v.as_str()) {
                        recovered_sid = sid.to_string();
                    }
                    if let Some(ts) = val.get("startedAtUnix").and_then(|v| v.as_u64()) {
                        recovered_started_at = ts;
                    }
                    if let Some(g) = val.get("game").and_then(|v| v.as_str()) {
                        recovered_game = g.to_string();
                    }
                    if let Some(s) = val.get("server").and_then(|v| v.as_str()) {
                        recovered_server = s.to_string();
                    }
                    if let Some(b) = val.get("truckBrand").and_then(|v| v.as_str()) {
                        recovered_brand = b.to_string();
                    }
                    if let Some(m) = val.get("truckModel").and_then(|v| v.as_str()) {
                        recovered_model = m.to_string();
                    }
                    if let Some(p) = val.get("licensePlate").and_then(|v| v.as_str()) {
                        recovered_plate = p.to_string();
                    }
                    if let Some(odo) = val.get("startOdometer").and_then(|v| v.as_f64()) {
                        recovered_start_odo = odo;
                    }
                    if let Some(fuel) = val.get("startFuel").and_then(|v| v.as_f64()) {
                        recovered_start_fuel = fuel;
                    }
                    if let Some(smart) = val.get("isSmartAutoMode").and_then(|v| v.as_bool()) {
                        recovered_smart = smart;
                    }
                    if let Some(vm) = val.get("vehicleMode").and_then(|v| v.as_str()) {
                        recovered_mode = VehicleMode::from_str_lossy(vm);
                    }
                }
                "current_work_start" => {
                    if let Some(tr_val) = val.get("tracker") {
                        if let Ok(tr) = serde_json::from_value::<ActiveWorkTracker>(tr_val.clone())
                        {
                            recovered_current = Some(tr);
                        }
                    }
                }
                "work_log" => {
                    if let Some(entry_val) = val.get("entry") {
                        if let Ok(entry) = serde_json::from_value::<WorkLogEntry>(entry_val.clone())
                        {
                            recovered_logs.push(entry);
                        }
                    }
                }
                "event" => {
                    if let Some(ev_val) = val.get("event") {
                        if let Ok(ev) =
                            serde_json::from_value::<TachographEventEntry>(ev_val.clone())
                        {
                            recovered_events.push(ev);
                        }
                    }
                }
                "trace_batch" => {
                    if let Some(arr) = val.get("rows").and_then(|v| v.as_array()) {
                        for row in arr {
                            if let Some(cols) = row.as_array() {
                                recovered_trace.push(cols.clone());
                            }
                        }
                    }
                }
                "cost_totals" => {
                    if let Some(fc) = val.get("finesCount").and_then(|v| v.as_u64()) {
                        recovered_fines_count = fc as u32;
                    }
                    if let Some(fa) = val.get("finesAmount").and_then(|v| v.as_f64()) {
                        recovered_fines_amount = fa;
                    }
                    if let Some(ta) = val.get("tollsAmount").and_then(|v| v.as_f64()) {
                        recovered_tolls_amount = ta;
                    }
                    if let Some(fer) = val.get("ferryAmount").and_then(|v| v.as_f64()) {
                        recovered_ferry_amount = fer;
                    }
                }
                _ => {}
            }
        }

        if !recovered_sid.is_empty() {
            self.session_id = recovered_sid;
            self.active = true;
            self.started_at_unix = if recovered_started_at > 0 {
                recovered_started_at
            } else {
                now_unix_secs()
            };
            self.game = recovered_game;
            self.server = recovered_server;
            self.truck_brand = recovered_brand;
            self.truck_model = recovered_model;
            self.license_plate = recovered_plate;
            self.start_odometer = recovered_start_odo;
            self.start_fuel = recovered_start_fuel;
            self.is_smart_auto_mode = recovered_smart;
            self.vehicle_mode = recovered_mode;
            self.work_logs = recovered_logs;
            self.events = recovered_events;
            self.last_wal_flushed_trace_len = recovered_trace.len();
            self.trace_rows = recovered_trace;
            self.current_work = recovered_current;
            self.fines_count = recovered_fines_count;
            self.fines_amount = recovered_fines_amount;
            self.tolls_amount = recovered_tolls_amount;
            self.ferry_amount = recovered_ferry_amount;
        }
    }
}

pub fn append_wal_line_to_path(wal_path: &Path, val: &serde_json::Value) {
    match serde_json::to_string(val) {
        Ok(line) => match OpenOptions::new().create(true).append(true).open(wal_path) {
            Ok(mut file) => {
                if let Err(e) = writeln!(file, "{}", line) {
                    eprintln!("Failed to write to WAL file {:?}: {}", wal_path, e);
                }
            }
            Err(e) => {
                eprintln!("Failed to open WAL file {:?}: {}", wal_path, e);
            }
        },
        Err(e) => {
            eprintln!("Failed to serialize WAL line: {}", e);
        }
    }
}

pub fn get_wal_dir(app: &tauri::AppHandle) -> PathBuf {
    let mut path = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    path.push("tachograph_wal");
    let _ = fs::create_dir_all(&path);
    path
}

pub fn get_queue_dir(app: &tauri::AppHandle) -> PathBuf {
    let mut path = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    path.push("tachograph_queue");
    let _ = fs::create_dir_all(&path);
    path
}

pub fn count_pending_queue_files(app: &tauri::AppHandle) -> usize {
    let dir = get_queue_dir(app);
    fs::read_dir(dir)
        .ok()
        .map(|rd| {
            rd.filter_map(Result::ok)
                .filter(|e| {
                    e.path()
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| n.ends_with(".json.gz"))
                        .unwrap_or(false)
                })
                .count()
        })
        .unwrap_or(0)
}

fn upload_single_queue_file(path: &Path) -> bool {
    let file = match fs::File::open(path) {
        Ok(f) => f,
        Err(_) => return false,
    };
    let mut decoder = GzDecoder::new(file);
    let mut json_str = String::new();
    if decoder.read_to_string(&mut json_str).is_err() {
        return false;
    }

    let client = match reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
    {
        Ok(c) => c,
        Err(_) => return false,
    };

    let url = format!("{}/api/telemetry/tachograph", PORTAL_BASE_URL);
    match client
        .post(&url)
        .header("Content-Type", "application/json")
        .body(json_str)
        .send()
    {
        Ok(resp) => resp.status().is_success(),
        Err(_) => false,
    }
}

pub fn flush_pending_uploads(app: &tauri::AppHandle) -> (usize, usize) {
    let dir = get_queue_dir(app);
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return (0, 0),
    };
    let mut sent = 0;
    let mut remaining = 0;
    for entry in entries.filter_map(Result::ok) {
        let p = entry.path();
        let is_gz = p
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.ends_with(".json.gz"))
            .unwrap_or(false);
        if !is_gz {
            continue;
        }
        if upload_single_queue_file(&p) {
            let _ = fs::remove_file(&p);
            sent += 1;
        } else {
            remaining += 1;
        }
    }
    (sent, remaining)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_work_tracker_preserves_fuel_and_cargo_details() {
        let mut tel = TelemetryData::default();
        tel.odometer = 1250.5;
        tel.x = 10.0;
        tel.z = 20.0;

        let tracker = ActiveWorkTracker {
            seq: 2,
            work_type: WorkType::Refuel,
            is_loaded: true,
            road_type: RoadType::Highway,
            started_at_unix: 1000,
            start_odo: 1200.0,
            start_x: 1.0,
            start_z: 2.0,
            location_name: "Tokyo".to_string(),
            cargo_code: "C001".to_string(),
            cargo_name: "電子部品".to_string(),
            quantity: Some(12.0),
            weight_tons: 18.5,
            shipper_code: Some("SH-09".to_string()),
            order_no: Some("ORD-2026-A1".to_string()),
            fuel_station_type: Some("宇佐美".to_string()),
            fuel_liters: Some(240.5),
            oil_checked: true,
        };
        let entry = tracker.into_work_log_entry(1600, &tel);
        assert_eq!(entry.fuel_station_type.as_deref(), Some("宇佐美"));
        assert_eq!(entry.fuel_liters, Some(240.5));
        assert_eq!(entry.oil_checked, Some(true));
        assert_eq!(entry.shipper_code.as_deref(), Some("SH-09"));
        assert_eq!(entry.order_no.as_deref(), Some("ORD-2026-A1"));
        assert_eq!(entry.quantity, Some(12.0));
        assert_eq!(entry.weight_tons, Some(18.5));
        assert_eq!(entry.duration_sec, 600);
    }

    #[test]
    fn wal_recovery_restores_full_session_state() {
        let tmp_path = std::env::temp_dir().join(format!(
            "enjoy_wal_test_{}_{}.jsonl",
            std::process::id(),
            now_unix_secs()
        ));
        let _ = fs::remove_file(&tmp_path);

        append_wal_line_to_path(
            &tmp_path,
            &serde_json::json!({
                "kind": "session_start",
                "sessionId": "tacho_test_42",
                "startedAtUnix": 1_700_000_000u64,
                "game": "ets2",
                "server": "Simulation 1",
                "truckBrand": "Scania",
                "truckModel": "S 730",
                "licensePlate": "ENJ-123",
                "startOdometer": 555.5,
                "startFuel": 410.0,
                "isSmartAutoMode": false,
                "vehicleMode": "bus"
            }),
        );
        append_wal_line_to_path(
            &tmp_path,
            &serde_json::json!({
                "kind": "current_work_start",
                "tracker": {
                    "seq": 3,
                    "workType": "bus_boarding",
                    "isLoaded": true,
                    "roadType": "city",
                    "startedAtUnix": 1_700_000_100u64,
                    "startOdo": 560.0,
                    "startX": 10.0,
                    "startZ": 20.0,
                    "locationName": "Paris",
                    "cargoCode": "",
                    "cargoName": "乗客38名",
                    "quantity": 38.0,
                    "weightTons": 3.0,
                    "shipperCode": "TOUR-1",
                    "orderNo": "BUS-99",
                    "fuelStationType": null,
                    "fuelLiters": null,
                    "oilChecked": false
                }
            }),
        );
        append_wal_line_to_path(
            &tmp_path,
            &serde_json::json!({
                "kind": "trace_batch",
                "rows": [[0, 10.0, 20.0, 1.0, 0.0, 50.0, 600, 0, 0.0, 0.0, 0.0, 409.5, 2]]
            }),
        );
        append_wal_line_to_path(
            &tmp_path,
            &serde_json::json!({
                "kind": "cost_totals",
                "finesCount": 2,
                    "finesAmount": 500.0,
                "tollsAmount": 45.0,
                "ferryAmount": 120.0
            }),
        );

        let mut rec = SessionRecorder::new();
        rec.recover_wal_from_path(&tmp_path);
        let _ = fs::remove_file(&tmp_path);

        assert!(rec.active);
        assert_eq!(rec.session_id, "tacho_test_42");
        assert_eq!(rec.started_at_unix, 1_700_000_000);
        assert_eq!(rec.server, "Simulation 1");
        assert_eq!(rec.start_odometer, 555.5);
        assert_eq!(rec.start_fuel, 410.0);
        assert_eq!(rec.vehicle_mode, VehicleMode::Bus);
        assert_eq!(rec.trace_rows.len(), 1);
        assert_eq!(rec.fines_count, 2);
        assert_eq!(rec.fines_amount, 500.0);
        assert_eq!(rec.tolls_amount, 45.0);
        assert_eq!(rec.ferry_amount, 120.0);
        let cur = rec.current_work.expect("current_work must be restored");
        assert_eq!(cur.work_type, WorkType::BusBoarding);
        assert_eq!(cur.order_no.as_deref(), Some("BUS-99"));
    }
}
