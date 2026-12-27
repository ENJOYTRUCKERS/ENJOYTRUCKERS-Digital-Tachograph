use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use tauri::State;

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GeofenceZone {
    pub id: String,
    pub name: String,
    pub x: f64,
    pub z: f64, // maps to SCS z coordinate
    pub radius_m: f64,
    pub suppress_recording: bool,
    pub auto_city_road: bool,
    pub voice_caution: bool,
    pub caution_text: Option<String>,
    pub auto_work_type: Option<String>,
    pub enabled: bool,
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GeofenceTransitionKind {
    Enter,
    Exit,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GeofenceEvent {
    pub zone_id: String,
    pub zone_name: String,
    pub transition: GeofenceTransitionKind,
    pub suppress_recording: bool,
    pub auto_city_road: bool,
    pub voice_caution: bool,
    pub caution_text: Option<String>,
    pub auto_work_type: Option<String>,
}

pub struct GeofenceEvaluator {
    pub zones: Vec<GeofenceZone>,
    active_zone_ids: HashSet<String>,
    grid: std::collections::HashMap<(i32, i32), Vec<usize>>,
}

impl Default for GeofenceEvaluator {
    fn default() -> Self {
        Self {
            zones: Vec::new(),
            active_zone_ids: HashSet::new(),
            grid: std::collections::HashMap::new(),
        }
    }
}

impl GeofenceEvaluator {
    pub fn set_zones(&mut self, zones: Vec<GeofenceZone>) {
        let valid_ids: HashSet<String> = zones.iter().map(|z| z.id.clone()).collect();
        self.active_zone_ids.retain(|id| valid_ids.contains(id));
        self.zones = zones;
        self.grid.clear();
        for (i, zone) in self.zones.iter().enumerate() {
            let cell_size = 500.0;
            let min_x = ((zone.x - zone.radius_m) / cell_size).floor() as i32;
            let max_x = ((zone.x + zone.radius_m) / cell_size).floor() as i32;
            let min_z = ((zone.z - zone.radius_m) / cell_size).floor() as i32;
            let max_z = ((zone.z + zone.radius_m) / cell_size).floor() as i32;
            for gx in min_x..=max_x {
                for gz in min_z..=max_z {
                    self.grid.entry((gx, gz)).or_default().push(i);
                }
            }
        }
    }

    pub fn is_recording_suppressed(&self) -> bool {
        self.zones
            .iter()
            .any(|z| z.enabled && z.suppress_recording && self.active_zone_ids.contains(&z.id))
    }

    /// Evaluates vehicle position (x, z) with 15% exit hysteresis to prevent flicker.
    pub fn evaluate(&mut self, x: f64, z: f64) -> Vec<GeofenceEvent> {
        let mut events = Vec::new();
        let cell_size = 500.0;
        let gx = (x / cell_size).floor() as i32;
        let gz = (z / cell_size).floor() as i32;
        let mut checked = HashSet::new();

        for dx_cell in -1..=1 {
            for dz_cell in -1..=1 {
                if let Some(indices) = self.grid.get(&(gx + dx_cell, gz + dz_cell)) {
                    for &idx in indices {
                    if !checked.insert(idx) { continue; }
                    let zone = &self.zones[idx];
                    if !zone.enabled || zone.radius_m <= 0.0 { continue; }
                    let dx = x - zone.x;
                    let dz = z - zone.z;
                    let dist = (dx * dx + dz * dz).sqrt();
                    let inside = self.active_zone_ids.contains(&zone.id);

                    if !inside && dist <= zone.radius_m {
                        self.active_zone_ids.insert(zone.id.clone());
                        events.push(GeofenceEvent {
                            zone_id: zone.id.clone(),
                            zone_name: zone.name.clone(),
                            transition: GeofenceTransitionKind::Enter,
                            suppress_recording: zone.suppress_recording,
                            auto_city_road: zone.auto_city_road,
                            voice_caution: zone.voice_caution,
                            caution_text: zone.caution_text.clone(),
                            auto_work_type: zone.auto_work_type.clone(),
                        });
                    } else if inside && dist > zone.radius_m * 1.15 {
                        self.active_zone_ids.remove(&zone.id);
                        events.push(GeofenceEvent {
                            zone_id: zone.id.clone(),
                            zone_name: zone.name.clone(),
                            transition: GeofenceTransitionKind::Exit,
                            suppress_recording: zone.suppress_recording,
                            auto_city_road: false,
                            voice_caution: false,
                            caution_text: None,
                            auto_work_type: None,
                        });
                    }
                }
            }
        }
        }
        events
    }
}

pub struct GeofenceManager {
    pub evaluator: Arc<Mutex<GeofenceEvaluator>>,
}

impl Default for GeofenceManager {
    fn default() -> Self {
        Self {
            evaluator: Arc::new(Mutex::new(GeofenceEvaluator::default())),
        }
    }
}

#[tauri::command]
pub fn set_geofence_zones(
    zones: Vec<GeofenceZone>,
    mgr: State<'_, GeofenceManager>,
) -> Result<usize, String> {
    let mut ev = mgr.evaluator.lock().map_err(|e| e.to_string())?;
    let count = zones.len();
    ev.set_zones(zones);
    Ok(count)
}

#[tauri::command]
pub fn get_geofence_zones(mgr: State<'_, GeofenceManager>) -> Vec<GeofenceZone> {
    mgr.evaluator
        .lock()
        .map(|ev| ev.zones.clone())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geofence_fires_four_actions_with_hysteresis() {
        let mut eval = GeofenceEvaluator::default();
        eval.set_zones(vec![GeofenceZone {
            id: "z1".to_string(),
            name: "東京配送センター".to_string(),
            x: 100.0,
            z: 200.0,
            radius_m: 100.0,
            suppress_recording: true,
            auto_city_road: true,
            voice_caution: true,
            caution_text: Some("構内徐行 15km/h".to_string()),
            auto_work_type: Some("loading".to_string()),
            enabled: true,
        }]);

        // Outside
        assert!(eval.evaluate(300.0, 200.0).is_empty());
        assert!(!eval.is_recording_suppressed());

        // Enter
        let enter = eval.evaluate(150.0, 200.0);
        assert_eq!(enter.len(), 1);
        assert_eq!(enter[0].transition, GeofenceTransitionKind::Enter);
        assert!(enter[0].suppress_recording);
        assert!(enter[0].auto_city_road);
        assert!(enter[0].voice_caution);
        assert_eq!(enter[0].auto_work_type.as_deref(), Some("loading"));
        assert!(eval.is_recording_suppressed());

        // Within hysteresis band (110m <= 115m) -> no exit
        assert!(eval.evaluate(210.0, 200.0).is_empty());
        assert!(eval.is_recording_suppressed());

        // Outside hysteresis band (120m > 115m) -> exit
        let exit = eval.evaluate(220.0, 200.0);
        assert_eq!(exit.len(), 1);
        assert_eq!(exit[0].transition, GeofenceTransitionKind::Exit);
        assert!(!eval.is_recording_suppressed());
    }
}
