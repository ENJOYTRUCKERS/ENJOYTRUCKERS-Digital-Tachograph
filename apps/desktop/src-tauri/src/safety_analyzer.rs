use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Clone, Debug)]
struct RawSample {
    t_sec: f64,
    g_lat: f64,
    g_vert: f64,
    g_long: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DetectedGEventKind {
    HarshAccel,
    HarshBrake,
    HarshCorner,
    HighJerk,
    Impact,
}

impl DetectedGEventKind {
    pub fn as_event_type(&self) -> &'static str {
        match self {
            DetectedGEventKind::HarshAccel => "harsh_accel",
            DetectedGEventKind::HarshBrake => "harsh_brake",
            DetectedGEventKind::HarshCorner => "harsh_corner",
            DetectedGEventKind::HighJerk => "high_jerk",
            DetectedGEventKind::Impact => "impact",
        }
    }

    pub fn severity(&self) -> &'static str {
        match self {
            DetectedGEventKind::Impact => "critical",
            _ => "warning",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedGEvent {
    pub kind: DetectedGEventKind,
    pub g_force: f64,
    pub speed_kmh: f64,
    pub speed_limit_kmh: f64,
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DetectedSafetyAlertKind {
    Speeding,
    HighRpm,
    LongIdle,
    ShoulderOffroad,
}

impl DetectedSafetyAlertKind {
    pub fn as_event_type(&self) -> &'static str {
        match self {
            DetectedSafetyAlertKind::Speeding => "speeding",
            DetectedSafetyAlertKind::HighRpm => "high_rpm",
            DetectedSafetyAlertKind::LongIdle => "long_idle",
            DetectedSafetyAlertKind::ShoulderOffroad => "shoulder_offroad",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedSafetyAlert {
    pub kind: DetectedSafetyAlertKind,
    pub severity: String,
    pub message: String,
    pub value: f64,
    pub threshold: f64,
    pub speed_kmh: f64,
    pub speed_limit_kmh: f64,
}

pub const RULE_430_LIMIT_SEC: u64 = 14_400; // 4 hours
pub const RULE_430_WARNING_SEC: u64 = 12_600; // 3.5 hours
pub const RULE_430_REQUIRED_BREAK_SEC: u64 = 1_800; // 30 minutes cumulative
pub const RULE_430_MIN_SPLIT_SEC: u64 = 600; // 10 minutes minimum per split

pub const HARSH_G_MIN_SUSTAIN_SEC: f64 = 1.5;
pub const IMPACT_MIN_SUSTAIN_SEC: f64 = 0.10;
pub const JERK_MIN_SUSTAIN_SEC: f64 = 0.20;

pub struct SafetyAnalyzer {
    window_buf: VecDeque<RawSample>,
    excluded_until_sec: f64,
    prev_active_t_sec: Option<f64>,
    prev_avg_gx: f64,
    prev_avg_gz: f64,

    accel_start: Option<f64>,
    brake_start: Option<f64>,
    corner_start: Option<f64>,
    impact_start: Option<f64>,
    jerk_start: Option<f64>,

    last_accel_trigger: f64,
    last_brake_trigger: f64,
    last_corner_trigger: f64,
    last_impact_trigger: f64,
    last_jerk_trigger: f64,

    pub harsh_accel_count: u32,
    pub harsh_brake_count: u32,
    pub harsh_corner_count: u32,
    pub high_jerk_count: u32,
    pub impact_count: u32,

    pub max_forward_g: f64,
    pub max_brake_g: f64,
    pub max_lateral_g: f64,
    pub max_vertical_g: f64,

    pub smoothed_g_lat: f64,
    pub smoothed_g_vert: f64,
    pub smoothed_g_long: f64,

    // 430 & Second-level metrics
    pub continuous_driving_sec: u64,
    pub max_continuous_driving_sec: u64,
    pub total_driving_sec: u64,
    pub current_non_driving_streak_sec: u64,
    pub flushed_non_driving_sec: u64,
    pub break_bank_sec: u64,
    pub total_valid_break_sec: u64,
    pub is_430_warning: bool,
    pub is_430_violation: bool,
    pub had_any_430_violation: bool,
    pub violation_430_count: u32,
    pub alerted_430_warning: bool,
    pub alerted_430_violation: bool,

    pub driving_samples: u64,
    pub compliant_speed_samples: u64,
    pub speeding_seconds: u32,
    pub max_speed_over_kmh: f64,
    pub rpm_over_seconds: u32,
    pub idle_seconds: u32,
    pub shoulder_offroad_seconds: u32,

    // Real-time alert streak & cooldown tracking (logical session elapsed seconds)
    session_tick_sec: u64,
    speeding_streak_sec: u64,
    rpm_over_streak_sec: u64,
    idle_streak_sec: u64,
    offroad_streak_sec: u64,
    last_speeding_alert_sec: Option<u64>,
    last_rpm_alert_sec: Option<u64>,
    last_idle_alert_sec: Option<u64>,
    last_offroad_alert_sec: Option<u64>,
}

impl Default for SafetyAnalyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl SafetyAnalyzer {
    pub fn new() -> Self {
        Self {
            window_buf: VecDeque::with_capacity(16),
            excluded_until_sec: f64::NEG_INFINITY,
            prev_active_t_sec: None,
            prev_avg_gx: 0.0,
            prev_avg_gz: 0.0,
            accel_start: None,
            brake_start: None,
            corner_start: None,
            impact_start: None,
            jerk_start: None,
            last_accel_trigger: f64::NEG_INFINITY,
            last_brake_trigger: f64::NEG_INFINITY,
            last_corner_trigger: f64::NEG_INFINITY,
            last_impact_trigger: f64::NEG_INFINITY,
            last_jerk_trigger: f64::NEG_INFINITY,
            harsh_accel_count: 0,
            harsh_brake_count: 0,
            harsh_corner_count: 0,
            high_jerk_count: 0,
            impact_count: 0,
            max_forward_g: 0.0,
            max_brake_g: 0.0,
            max_lateral_g: 0.0,
            max_vertical_g: 0.0,
            smoothed_g_lat: 0.0,
            smoothed_g_vert: 0.0,
            smoothed_g_long: 0.0,
            continuous_driving_sec: 0,
            max_continuous_driving_sec: 0,
            total_driving_sec: 0,
            current_non_driving_streak_sec: 0,
            flushed_non_driving_sec: 0,
            break_bank_sec: 0,
            total_valid_break_sec: 0,
            is_430_warning: false,
            is_430_violation: false,
            had_any_430_violation: false,
            violation_430_count: 0,
            alerted_430_warning: false,
            alerted_430_violation: false,
            driving_samples: 0,
            compliant_speed_samples: 0,
            speeding_seconds: 0,
            max_speed_over_kmh: 0.0,
            rpm_over_seconds: 0,
            idle_seconds: 0,
            shoulder_offroad_seconds: 0,
            session_tick_sec: 0,
            speeding_streak_sec: 0,
            rpm_over_streak_sec: 0,
            idle_streak_sec: 0,
            offroad_streak_sec: 0,
            last_speeding_alert_sec: None,
            last_rpm_alert_sec: None,
            last_idle_alert_sec: None,
            last_offroad_alert_sec: None,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    fn reset_sustain_windows(&mut self) {
        self.accel_start = None;
        self.brake_start = None;
        self.corner_start = None;
        self.impact_start = None;
        self.jerk_start = None;
        self.window_buf.clear();
        self.prev_active_t_sec = None;
    }

    pub fn notify_teleported_or_paused(&mut self, t_sec: f64) {
        let target = t_sec + 3.0;
        if target > self.excluded_until_sec {
            self.excluded_until_sec = target;
        }
        self.reset_sustain_windows();
    }

    /// Evaluates a 20Hz telemetry sample matching `src/lib/tachograph/gScoreAnalyzer.ts`.
    pub fn on_20hz_sample(
        &mut self,
        t_sec: f64,
        paused: bool,
        speed_kmh: f64,
        speed_limit_kmh: f64,
        x: f64,
        z: f64,
        g_lat: f64,
        g_vert: f64,
        g_long: f64,
        is_loaded: bool,
    ) -> Vec<DetectedGEvent> {
        let mut emitted = Vec::new();
        if !t_sec.is_finite() {
            return emitted;
        }

        if paused {
            self.notify_teleported_or_paused(t_sec);
            return emitted;
        }

        if let Some(prev_t) = self.prev_active_t_sec {
            if t_sec - prev_t > 5.0 {
                self.reset_sustain_windows();
            }
        }

        if t_sec < self.excluded_until_sec || speed_kmh.abs() <= 3.0 {
            self.window_buf.clear();
            self.accel_start = None;
            self.brake_start = None;
            self.corner_start = None;
            self.impact_start = None;
            self.jerk_start = None;
            self.smoothed_g_lat = g_lat;
            self.smoothed_g_vert = g_vert;
            self.smoothed_g_long = g_long;
            self.prev_active_t_sec = Some(t_sec);
            return emitted;
        }

        let dt_prev = match self.prev_active_t_sec {
            Some(prev) if t_sec > prev => (t_sec - prev).max(0.05),
            _ => 0.05,
        };

        self.window_buf.push_back(RawSample {
            t_sec,
            g_lat: if g_lat.is_finite() { g_lat } else { 0.0 },
            g_vert: if g_vert.is_finite() { g_vert } else { 0.0 },
            g_long: if g_long.is_finite() { g_long } else { 0.0 },
        });
        while self.window_buf.len() > 1 {
            if let Some(front) = self.window_buf.front() {
                if t_sec - front.t_sec > 0.4 {
                    self.window_buf.pop_front();
                    continue;
                }
            }
            break;
        }

        if self.window_buf.is_empty() {
            return emitted;
        }
        let n = self.window_buf.len() as f64;
        let (mut sum_gx, mut sum_gy, mut sum_gz) = (0.0, 0.0, 0.0);
        for item in &self.window_buf {
            sum_gx += item.g_lat;
            sum_gy += item.g_vert;
            sum_gz += item.g_long;
        }
        let avg_gx = (sum_gx / n).clamp(-100.0, 100.0);
        let avg_gy = (sum_gy / n).clamp(-100.0, 100.0);
        let avg_gz = (sum_gz / n).clamp(-100.0, 100.0);

        self.smoothed_g_lat = avg_gx;
        self.smoothed_g_vert = avg_gy;
        self.smoothed_g_long = avg_gz;

        let abs_gx = avg_gx.abs();
        let abs_gy = avg_gy.abs();
        let forward_g = if avg_gz > 0.0 { avg_gz } else { 0.0 };
        let brake_g = if avg_gz < 0.0 { -avg_gz } else { 0.0 };
        let composite_g = (avg_gx * avg_gx + avg_gy * avg_gy + avg_gz * avg_gz).sqrt();

        if forward_g > self.max_forward_g {
            self.max_forward_g = forward_g;
        }
        if brake_g > self.max_brake_g {
            self.max_brake_g = brake_g;
        }
        if abs_gx > self.max_lateral_g {
            self.max_lateral_g = abs_gx;
        }
        if abs_gy > self.max_vertical_g {
            self.max_vertical_g = abs_gy;
        }

        const COOLDOWN: f64 = 3.0;

        fn check_hold(
            exceeds: bool,
            start_ref: &mut Option<f64>,
            required: f64,
            last_trigger: &mut f64,
            t_sec: f64,
            dt_prev: f64,
        ) -> bool {
            if !exceeds {
                *start_ref = None;
                return false;
            }
            let st = match *start_ref {
                Some(v) => v,
                None => {
                    let s = t_sec - dt_prev;
                    *start_ref = Some(s);
                    s
                }
            };
            if t_sec - st >= required && t_sec - *last_trigger >= COOLDOWN {
                *start_ref = None;
                *last_trigger = t_sec;
                return true;
            }
            false
        }

        if is_loaded {
            if check_hold(
                forward_g >= 0.30,
                &mut self.accel_start,
                HARSH_G_MIN_SUSTAIN_SEC,
                &mut self.last_accel_trigger,
                t_sec,
                dt_prev,
            ) {
                self.harsh_accel_count += 1;
                emitted.push(DetectedGEvent {
                    kind: DetectedGEventKind::HarshAccel,
                    g_force: forward_g,
                    speed_kmh,
                    speed_limit_kmh,
                    x,
                    y: z,
                });
            }

            if check_hold(
                brake_g >= 0.35,
                &mut self.brake_start,
                HARSH_G_MIN_SUSTAIN_SEC,
                &mut self.last_brake_trigger,
                t_sec,
                dt_prev,
            ) {
                self.harsh_brake_count += 1;
                emitted.push(DetectedGEvent {
                    kind: DetectedGEventKind::HarshBrake,
                    g_force: brake_g,
                    speed_kmh,
                    speed_limit_kmh,
                    x,
                    y: z,
                });
            }

            if check_hold(
                abs_gx >= 0.35,
                &mut self.corner_start,
                HARSH_G_MIN_SUSTAIN_SEC,
                &mut self.last_corner_trigger,
                t_sec,
                dt_prev,
            ) {
                self.harsh_corner_count += 1;
                emitted.push(DetectedGEvent {
                    kind: DetectedGEventKind::HarshCorner,
                    g_force: abs_gx,
                    speed_kmh,
                    speed_limit_kmh,
                    x,
                    y: z,
                });
            }
        } else {
            self.accel_start = None;
            self.brake_start = None;
            self.corner_start = None;
            self.jerk_start = None;
        }

        let is_impact = abs_gy >= 0.80 || composite_g >= 0.90;
        if check_hold(
            is_impact,
            &mut self.impact_start,
            IMPACT_MIN_SUSTAIN_SEC,
            &mut self.last_impact_trigger,
            t_sec,
            dt_prev,
        ) {
            self.impact_count += 1;
            emitted.push(DetectedGEvent {
                kind: DetectedGEventKind::Impact,
                g_force: composite_g,
                speed_kmh,
                speed_limit_kmh,
                x,
                y: z,
            });
        }

        if is_loaded {
            if let Some(prev_t) = self.prev_active_t_sec {
                if t_sec > prev_t {
                    let jdt = (t_sec - prev_t).max(0.05);
                    let jmag = (((avg_gx - self.prev_avg_gx) / jdt).powi(2)
                        + ((avg_gz - self.prev_avg_gz) / jdt).powi(2))
                    .sqrt();
                    if check_hold(
                        jmag >= 0.85,
                        &mut self.jerk_start,
                        JERK_MIN_SUSTAIN_SEC,
                        &mut self.last_jerk_trigger,
                        t_sec,
                        dt_prev,
                    ) {
                        self.high_jerk_count += 1;
                        emitted.push(DetectedGEvent {
                            kind: DetectedGEventKind::HighJerk,
                            g_force: jmag,
                            speed_kmh,
                            speed_limit_kmh,
                            x,
                            y: z,
                        });
                    }
                }
            }
        }

        self.prev_active_t_sec = Some(t_sec);
        self.prev_avg_gx = avg_gx;
        self.prev_avg_gz = avg_gz;

        emitted
    }

    fn reset_430_cycle(&mut self) {
        self.continuous_driving_sec = 0;
        self.break_bank_sec = 0;
        self.current_non_driving_streak_sec = 0;
        self.flushed_non_driving_sec = 0;
        self.is_430_warning = false;
        self.is_430_violation = false;
        self.alerted_430_warning = false;
        self.alerted_430_violation = false;
    }

    /// 1Hz tick for Japanese 430 continuous-driving rule & speed/RPM/offroad counters + real-time alerts.
    pub fn on_1hz_tick(
        &mut self,
        is_working: bool,
        is_paused: bool,
        is_driving_work: bool,
        speed_kmh: f64,
        speed_limit_kmh: f64,
        rpm: f64,
        rpm_limit: f64,
        engine_enabled: bool,
        wheel_offroad: bool,
        elapsed_secs: u64,
    ) -> Vec<DetectedSafetyAlert> {
        let mut alerts = Vec::new();
        if !is_working || elapsed_secs == 0 {
            return alerts;
        }
        if is_paused && is_driving_work {
            return alerts;
        }

        let dt = elapsed_secs.min(5);
        self.session_tick_sec = self.session_tick_sec.saturating_add(dt);
        let now_tick = self.session_tick_sec;
        let is_moving = speed_kmh.abs() > 1.0;

        fn can_emit_alert(last: Option<u64>, now: u64, cooldown: u64) -> bool {
            match last {
                Some(prev) => now.saturating_sub(prev) >= cooldown,
                None => true,
            }
        }

        if is_driving_work && is_moving {
            // Flush non-driving split rest only if >= 10 minutes (avoid double counting already-flushed portion)
            if self.current_non_driving_streak_sec >= RULE_430_MIN_SPLIT_SEC {
                let unflushed = self
                    .current_non_driving_streak_sec
                    .saturating_sub(self.flushed_non_driving_sec);
                self.break_bank_sec += unflushed;
                self.total_valid_break_sec += unflushed;
                if self.break_bank_sec >= RULE_430_REQUIRED_BREAK_SEC {
                    self.reset_430_cycle();
                }
            }
            self.current_non_driving_streak_sec = 0;
            self.flushed_non_driving_sec = 0;
            self.idle_streak_sec = 0;

            self.continuous_driving_sec += dt;
            self.total_driving_sec += dt;
            if self.continuous_driving_sec > self.max_continuous_driving_sec {
                self.max_continuous_driving_sec = self.continuous_driving_sec;
            }
            if self.continuous_driving_sec >= RULE_430_WARNING_SEC {
                self.is_430_warning = true;
            }
            if self.continuous_driving_sec > RULE_430_LIMIT_SEC {
                if !self.is_430_violation {
                    self.is_430_violation = true;
                    self.had_any_430_violation = true;
                    self.violation_430_count = self.violation_430_count.saturating_add(1);
                }
            }

            // Speed & RPM & offroad metrics
            self.driving_samples += 1;
            if speed_limit_kmh > 0.0 && speed_kmh.abs() > speed_limit_kmh + 5.0 {
                self.speeding_seconds += dt as u32;
                let over = speed_kmh.abs() - speed_limit_kmh;
                if over > self.max_speed_over_kmh {
                    self.max_speed_over_kmh = over;
                }
                self.speeding_streak_sec += dt;
                if self.speeding_streak_sec >= 5
                    && can_emit_alert(self.last_speeding_alert_sec, now_tick, 60)
                {
                    self.last_speeding_alert_sec = Some(now_tick);
                    alerts.push(DetectedSafetyAlert {
                        kind: DetectedSafetyAlertKind::Speeding,
                        severity: if over >= 20.0 {
                            "critical".to_string()
                        } else {
                            "warning".to_string()
                        },
                        message: format!(
                            "速度超過を検知しました（制限 {:.0}km/h に対し {:.0}km/h）",
                            speed_limit_kmh,
                            speed_kmh.abs()
                        ),
                        value: (speed_kmh.abs() * 10.0).round() / 10.0,
                        threshold: speed_limit_kmh + 5.0,
                        speed_kmh: speed_kmh.abs(),
                        speed_limit_kmh,
                    });
                }
            } else {
                self.compliant_speed_samples += 1;
                self.speeding_streak_sec = 0;
            }

            if rpm_limit > 0.0 && rpm > rpm_limit * 0.9 {
                self.rpm_over_seconds += dt as u32;
                self.rpm_over_streak_sec += dt;
                if self.rpm_over_streak_sec >= 5
                    && can_emit_alert(self.last_rpm_alert_sec, now_tick, 60)
                {
                    self.last_rpm_alert_sec = Some(now_tick);
                    let threshold = rpm_limit * 0.9;
                    alerts.push(DetectedSafetyAlert {
                        kind: DetectedSafetyAlertKind::HighRpm,
                        severity: "warning".to_string(),
                        message: format!(
                            "高回転走行を検知しました（{:.0} rpm）",
                            rpm
                        ),
                        value: rpm.round(),
                        threshold: threshold.round(),
                        speed_kmh: speed_kmh.abs(),
                        speed_limit_kmh,
                    });
                }
            } else {
                self.rpm_over_streak_sec = 0;
            }

            if wheel_offroad && speed_kmh.abs() > 30.0 {
                self.shoulder_offroad_seconds += dt as u32;
                self.offroad_streak_sec += dt;
                if self.offroad_streak_sec >= 5
                    && can_emit_alert(self.last_offroad_alert_sec, now_tick, 60)
                {
                    self.last_offroad_alert_sec = Some(now_tick);
                    alerts.push(DetectedSafetyAlert {
                        kind: DetectedSafetyAlertKind::ShoulderOffroad,
                        severity: "warning".to_string(),
                        message: "路肩・未舗装路走行を検知しました".to_string(),
                        value: speed_kmh.abs(),
                        threshold: 30.0,
                        speed_kmh: speed_kmh.abs(),
                        speed_limit_kmh,
                    });
                }
            } else {
                self.offroad_streak_sec = 0;
            }
        } else {
            // Stationary or non-driving (rest, break, loading, unloading, ferry, wait...)
            self.speeding_streak_sec = 0;
            self.rpm_over_streak_sec = 0;
            self.offroad_streak_sec = 0;

            if self.continuous_driving_sec > 0 || self.break_bank_sec > 0 {
                self.current_non_driving_streak_sec += dt;

                let unflushed = self
                    .current_non_driving_streak_sec
                    .saturating_sub(self.flushed_non_driving_sec);
                if self.current_non_driving_streak_sec >= RULE_430_MIN_SPLIT_SEC
                    && self.break_bank_sec + unflushed >= RULE_430_REQUIRED_BREAK_SEC
                {
                    self.total_valid_break_sec += unflushed;
                    self.reset_430_cycle();
                }
            } else {
                self.current_non_driving_streak_sec = 0;
                self.flushed_non_driving_sec = 0;
            }

            if !is_paused && engine_enabled && !is_moving {
                self.idle_seconds += dt as u32;
                self.idle_streak_sec += dt;
                if self.idle_streak_sec >= 180
                    && can_emit_alert(self.last_idle_alert_sec, now_tick, 300)
                {
                    self.last_idle_alert_sec = Some(now_tick);
                    alerts.push(DetectedSafetyAlert {
                        kind: DetectedSafetyAlertKind::LongIdle,
                        severity: "info".to_string(),
                        message: format!(
                            "長時間アイドリングを検知しました（{}分）",
                            self.idle_streak_sec / 60
                        ),
                        value: self.idle_streak_sec as f64,
                        threshold: 180.0,
                        speed_kmh: speed_kmh.abs(),
                        speed_limit_kmh,
                    });
                }
            } else {
                self.idle_streak_sec = 0;
            }
        }

        alerts
    }

    pub fn finalize_break_totals(&self) -> (u64, u64) {
        let mut bank = self.break_bank_sec;
        let mut valid_total = self.total_valid_break_sec;
        if self.current_non_driving_streak_sec >= RULE_430_MIN_SPLIT_SEC {
            let unflushed = self
                .current_non_driving_streak_sec
                .saturating_sub(self.flushed_non_driving_sec);
            bank += unflushed;
            valid_total += unflushed;
        }
        (bank, valid_total)
    }

    pub fn g_score(&self, distance_driven_km: f64) -> f64 {
        let eff_dist = distance_driven_km.max(10.0);
        let weighted = self.harsh_accel_count as f64 * 1.0
            + self.harsh_brake_count as f64 * 1.5
            + self.harsh_corner_count as f64 * 1.2
            + self.high_jerk_count as f64 * 0.8
            + self.impact_count as f64 * 3.0;
        let per_100 = (weighted / eff_dist) * 100.0;
        let raw = 100.0 - per_100 * 8.0;
        (raw.clamp(0.0, 100.0) * 10.0).round() / 10.0
    }

    pub fn g_rank(&self, distance_driven_km: f64) -> &'static str {
        let s = self.g_score(distance_driven_km);
        if s >= 95.0 {
            "S"
        } else if s >= 80.0 {
            "A"
        } else if s >= 60.0 {
            "B"
        } else if s >= 40.0 {
            "C"
        } else {
            "D"
        }
    }

    pub fn speed_compliance_rate(&self) -> f64 {
        if self.driving_samples == 0 {
            return 100.0;
        }
        ((self.compliant_speed_samples as f64 / self.driving_samples as f64) * 1000.0).round() / 10.0
    }

    pub fn to_summary_json(&self, distance_driven_km: f64) -> serde_json::Value {
        let (_bank, total_valid_break_sec) = self.finalize_break_totals();
        let score = self.g_score(distance_driven_km);
        let rank = self.g_rank(distance_driven_km);
        serde_json::json!({
            "maxContinuousDrivingSec": self.max_continuous_driving_sec,
            "totalDrivingSec": self.total_driving_sec,
            "totalDrivingSeconds": self.total_driving_sec,
            "realDrivingSeconds": self.total_driving_sec,
            "totalBreakSec": total_valid_break_sec,
            "totalBreakSeconds": total_valid_break_sec,
            "violation430": self.had_any_430_violation,
            "is430Violation": self.had_any_430_violation,
            "violation430Count": self.violation_430_count,
            "gScore": score,
            "gRank": rank,
            "harshAccelCount": self.harsh_accel_count,
            "harshBrakeCount": self.harsh_brake_count,
            "harshCornerCount": self.harsh_corner_count,
            "highJerkCount": self.high_jerk_count,
            "impactCount": self.impact_count,
            "maxForwardG": (self.max_forward_g * 1000.0).round() / 1000.0,
            "maxBrakeG": (self.max_brake_g * 1000.0).round() / 1000.0,
            "maxLateralG": (self.max_lateral_g * 1000.0).round() / 1000.0,
            "maxVerticalG": (self.max_vertical_g * 1000.0).round() / 1000.0,
            "speedComplianceRate": self.speed_compliance_rate(),
            "speedingSeconds": self.speeding_seconds,
            "maxSpeedOverKmh": (self.max_speed_over_kmh * 10.0).round() / 10.0,
            "rpmOverSeconds": self.rpm_over_seconds,
            "idleSeconds": self.idle_seconds,
            "shoulderOffroadSeconds": self.shoulder_offroad_seconds,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_20hz_sample_emits_event_with_y_set_to_z() {
        let mut analyzer = SafetyAnalyzer::new();
        let mut events = Vec::new();
        for i in 0..35 {
            let t = 10.0 + (i as f64) * 0.05;
            let emitted = analyzer.on_20hz_sample(t, false, 60.0, 80.0, 123.5, -456.25, 0.0, 0.0, 0.5, true);
            events.extend(emitted);
        }
        assert!(!events.is_empty(), "Expected harsh_accel event to be emitted");
        let ev = &events[0];
        assert!((ev.x - 123.5).abs() < 1e-9);
        assert!((ev.y - (-456.25)).abs() < 1e-9);
    }

    #[test]
    fn on_20hz_sample_skips_harsh_braking_when_empty_but_keeps_impact() {
        let mut analyzer = SafetyAnalyzer::new();
        let mut events = Vec::new();
        // 2.0s sustained harsh braking (-0.50G) while empty -> must NOT count harsh_brake
        for i in 0..42 {
            let t = 10.0 + (i as f64) * 0.05;
            let emitted = analyzer.on_20hz_sample(t, false, 60.0, 80.0, 0.0, 0.0, 0.0, 0.0, -0.50, false);
            events.extend(emitted);
        }
        assert_eq!(analyzer.harsh_brake_count, 0);
        assert!(events.is_empty());

        // Impact event while empty MUST still trigger
        let mut impact_events = Vec::new();
        for i in 0..10 {
            let t = 20.0 + (i as f64) * 0.05;
            let emitted = analyzer.on_20hz_sample(t, false, 60.0, 80.0, 0.0, 0.0, 0.0, 1.2, 0.0, false);
            impact_events.extend(emitted);
        }
        assert_eq!(analyzer.impact_count, 1);
        assert!(impact_events.iter().any(|e| matches!(e.kind, DetectedGEventKind::Impact)));
    }

    #[test]
    fn on_20hz_sample_requires_1_5s_sustain_when_loaded() {
        let mut analyzer = SafetyAnalyzer::new();
        // 1.0s sustained harsh braking (-0.50G) while loaded -> below 1.5s threshold
        for i in 0..20 {
            let t = 10.0 + (i as f64) * 0.05;
            analyzer.on_20hz_sample(t, false, 60.0, 80.0, 0.0, 0.0, 0.0, 0.0, -0.50, true);
        }
        assert_eq!(analyzer.harsh_brake_count, 0);

        // Continue beyond 1.5s -> triggers exactly once
        for i in 20..35 {
            let t = 10.0 + (i as f64) * 0.05;
            analyzer.on_20hz_sample(t, false, 60.0, 80.0, 0.0, 0.0, 0.0, 0.0, -0.50, true);
        }
        assert_eq!(analyzer.harsh_brake_count, 1);
    }

    #[test]
    fn on_1hz_tick_resets_continuous_driving_and_break_immediately_at_30min_while_stationary_in_driving_mode() {
        let mut analyzer = SafetyAnalyzer::new();
        // Drive for 2 hours
        for _ in 0..1440 {
            analyzer.on_1hz_tick(true, false, true, 70.0, 80.0, 1400.0, 2200.0, true, false, 5);
        }
        assert_eq!(analyzer.continuous_driving_sec, 7200);

        // Stop stationary in driving mode for 30 minutes (360 * 5s = 1800s) without manual rest end
        for _ in 0..360 {
            analyzer.on_1hz_tick(true, false, true, 0.0, 80.0, 600.0, 2200.0, false, false, 5);
        }
        assert_eq!(analyzer.continuous_driving_sec, 0);
        assert_eq!(analyzer.break_bank_sec, 0);
        assert_eq!(analyzer.current_non_driving_streak_sec, 0);
        assert_eq!(analyzer.total_valid_break_sec, 1800);
    }

    #[test]
    fn on_1hz_tick_keeps_break_zero_after_30min_reset_until_driving_resumes() {
        let mut analyzer = SafetyAnalyzer::new();
        for _ in 0..720 {
            analyzer.on_1hz_tick(true, false, true, 70.0, 80.0, 1400.0, 2200.0, true, false, 5);
        }
        assert_eq!(analyzer.continuous_driving_sec, 3600);

        // 30-min rest resets everything immediately
        for _ in 0..360 {
            analyzer.on_1hz_tick(true, false, false, 0.0, 80.0, 0.0, 2200.0, false, false, 5);
        }
        assert_eq!(analyzer.continuous_driving_sec, 0);
        assert_eq!(analyzer.current_non_driving_streak_sec, 0);
        assert_eq!(analyzer.total_valid_break_sec, 1800);

        // Stay in rest for another 10 minutes -> break streak & continuous driving stay 0
        for _ in 0..120 {
            analyzer.on_1hz_tick(true, false, false, 0.0, 80.0, 0.0, 2200.0, false, false, 5);
        }
        assert_eq!(analyzer.continuous_driving_sec, 0);
        assert_eq!(analyzer.break_bank_sec, 0);
        assert_eq!(analyzer.current_non_driving_streak_sec, 0);
        assert_eq!(analyzer.total_valid_break_sec, 1800);
    }

    #[test]
    fn on_1hz_tick_tracks_430_warning_and_violation() {
        let mut analyzer = SafetyAnalyzer::new();
        for _ in 0..2520 {
            analyzer.on_1hz_tick(true, false, true, 70.0, 80.0, 1400.0, 2200.0, true, false, 5);
        }
        assert!(analyzer.is_430_warning);
        assert!(!analyzer.is_430_violation);

        for _ in 0..400 {
            analyzer.on_1hz_tick(true, false, true, 70.0, 80.0, 1400.0, 2200.0, true, false, 5);
        }
        assert!(analyzer.is_430_violation);
        assert_eq!(analyzer.violation_430_count, 1);
    }

    #[test]
    fn on_1hz_tick_resets_430_flags_after_30min_break_and_accumulates_violations() {
        let mut analyzer = SafetyAnalyzer::new();
        // Exceed 4h once
        for _ in 0..2900 {
            analyzer.on_1hz_tick(true, false, true, 70.0, 80.0, 1400.0, 2200.0, true, false, 5);
        }
        assert!(analyzer.is_430_warning);
        assert!(analyzer.is_430_violation);
        assert_eq!(analyzer.violation_430_count, 1);

        // Take a continuous 30-min rest (360 * 5s = 1800s)
        for _ in 0..360 {
            analyzer.on_1hz_tick(true, false, false, 0.0, 80.0, 0.0, 2200.0, false, false, 5);
        }
        assert_eq!(analyzer.continuous_driving_sec, 0);
        assert!(!analyzer.is_430_warning);
        assert!(!analyzer.is_430_violation);
        assert_eq!(analyzer.total_valid_break_sec, 1800);

        // Resume and exceed 4h a second time
        for _ in 0..2900 {
            analyzer.on_1hz_tick(true, false, true, 70.0, 80.0, 1400.0, 2200.0, true, false, 5);
        }
        assert!(analyzer.is_430_violation);
        assert_eq!(analyzer.violation_430_count, 2);
        assert!(analyzer.had_any_430_violation);
        // Ensure break wasn't double counted on resume
        assert_eq!(analyzer.total_valid_break_sec, 1800);
    }

    #[test]
    fn on_1hz_tick_resets_430_flags_with_split_breaks_10m_plus_20m() {
        let mut analyzer = SafetyAnalyzer::new();
        for _ in 0..2600 {
            analyzer.on_1hz_tick(true, false, true, 70.0, 80.0, 1400.0, 2200.0, true, false, 5);
        }
        assert!(analyzer.is_430_warning);

        // 10-min split break (120 * 5s = 600s)
        for _ in 0..120 {
            analyzer.on_1hz_tick(true, false, false, 0.0, 80.0, 0.0, 2200.0, false, false, 5);
        }
        assert!(analyzer.is_430_warning);

        // Drive briefly (flushes 600s into bank)
        analyzer.on_1hz_tick(true, false, true, 70.0, 80.0, 1400.0, 2200.0, true, false, 5);
        assert_eq!(analyzer.break_bank_sec, 600);

        // 20-min split break (240 * 5s = 1200s)
        for _ in 0..240 {
            analyzer.on_1hz_tick(true, false, false, 0.0, 80.0, 0.0, 2200.0, false, false, 5);
        }
        assert_eq!(analyzer.continuous_driving_sec, 0);
        assert!(!analyzer.is_430_warning);
        assert!(!analyzer.is_430_violation);
        assert_eq!(analyzer.total_valid_break_sec, 1800);
    }

    #[test]
    fn on_1hz_tick_emits_safety_alerts_with_cooldown() {
        let mut analyzer = SafetyAnalyzer::new();
        let mut speeding_alerts = 0;
        let mut rpm_alerts = 0;
        let mut offroad_alerts = 0;
        for _ in 0..10 {
            for alert in analyzer.on_1hz_tick(true, false, true, 95.0, 80.0, 2100.0, 2200.0, true, true, 1) {
                match alert.kind {
                    DetectedSafetyAlertKind::Speeding => speeding_alerts += 1,
                    DetectedSafetyAlertKind::HighRpm => rpm_alerts += 1,
                    DetectedSafetyAlertKind::ShoulderOffroad => offroad_alerts += 1,
                    _ => {}
                }
            }
        }
        assert_eq!(speeding_alerts, 1);
        assert_eq!(rpm_alerts, 1);
        assert_eq!(offroad_alerts, 1);

        let mut idle_alerts = 0;
        for _ in 0..40 {
            for alert in analyzer.on_1hz_tick(true, false, false, 0.0, 80.0, 600.0, 2200.0, true, false, 5) {
                if alert.kind == DetectedSafetyAlertKind::LongIdle {
                    idle_alerts += 1;
                }
            }
        }
        assert_eq!(idle_alerts, 1);
    }

    #[test]
    fn on_1hz_tick_counts_break_even_while_game_is_paused() {
        let mut analyzer = SafetyAnalyzer::new();
        // Drive past 430 warning threshold
        for _ in 0..2600 {
            analyzer.on_1hz_tick(true, false, true, 70.0, 80.0, 1400.0, 2200.0, true, false, 5);
        }
        assert!(analyzer.is_430_warning);

        // Take a 30-min rest while game is paused (focus on tachograph / ESC menu)
        let mut idle_alerts = 0;
        for _ in 0..360 {
            for alert in analyzer.on_1hz_tick(true, true, false, 0.0, 80.0, 600.0, 2200.0, true, false, 5) {
                if alert.kind == DetectedSafetyAlertKind::LongIdle {
                    idle_alerts += 1;
                }
            }
        }
        assert_eq!(analyzer.continuous_driving_sec, 0);
        assert!(!analyzer.is_430_warning);
        assert!(!analyzer.is_430_violation);
        assert_eq!(analyzer.total_valid_break_sec, 1800);
        assert_eq!(idle_alerts, 0);
    }

    #[test]
    fn on_1hz_tick_pauses_driving_and_break_while_paused_in_driving_mode() {
        let mut analyzer = SafetyAnalyzer::new();
        for _ in 0..100 {
            analyzer.on_1hz_tick(true, true, true, 0.0, 80.0, 0.0, 2200.0, false, false, 5);
        }
        assert_eq!(analyzer.continuous_driving_sec, 0);
        assert_eq!(analyzer.current_non_driving_streak_sec, 0);
    }

    #[test]
    fn shoulder_offroad_ignores_low_speed_and_brief_contact_and_respects_60s_cooldown() {
        let mut analyzer = SafetyAnalyzer::new();

        // Low-speed unpaved yard/quarry driving (25 km/h) must not emit ShoulderOffroad alert
        let mut low_speed_alerts = 0;
        for _ in 0..20 {
            for alert in analyzer.on_1hz_tick(true, false, true, 25.0, 80.0, 1200.0, 2200.0, true, true, 1) {
                if alert.kind == DetectedSafetyAlertKind::ShoulderOffroad {
                    low_speed_alerts += 1;
                }
            }
        }
        assert_eq!(low_speed_alerts, 0);

        // Brief 4-second contact at highway speed must not emit alert
        let mut brief_alerts = 0;
        for _ in 0..4 {
            for alert in analyzer.on_1hz_tick(true, false, true, 65.0, 80.0, 1400.0, 2200.0, true, true, 1) {
                if alert.kind == DetectedSafetyAlertKind::ShoulderOffroad {
                    brief_alerts += 1;
                }
            }
        }
        assert_eq!(brief_alerts, 0);

        // 5th consecutive second emits first alert
        let mut first_alert = 0;
        for alert in analyzer.on_1hz_tick(true, false, true, 65.0, 80.0, 1400.0, 2200.0, true, true, 1) {
            if alert.kind == DetectedSafetyAlertKind::ShoulderOffroad {
                first_alert += 1;
            }
        }
        assert_eq!(first_alert, 1);

        // During 59s after alert (cooldown = 60s), no second alert should fire
        let mut cooldown_alerts = 0;
        for _ in 0..59 {
            for alert in analyzer.on_1hz_tick(true, false, true, 65.0, 80.0, 1400.0, 2200.0, true, true, 1) {
                if alert.kind == DetectedSafetyAlertKind::ShoulderOffroad {
                    cooldown_alerts += 1;
                }
            }
        }
        assert_eq!(cooldown_alerts, 0);

        // At 60s elapsed since first alert, second alert fires
        let mut second_alert = 0;
        for alert in analyzer.on_1hz_tick(true, false, true, 65.0, 80.0, 1400.0, 2200.0, true, true, 1) {
            if alert.kind == DetectedSafetyAlertKind::ShoulderOffroad {
                second_alert += 1;
            }
        }
        assert_eq!(second_alert, 1);
    }
}
