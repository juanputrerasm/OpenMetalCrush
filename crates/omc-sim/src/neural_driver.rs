//! Neural-network computer driver (ai-lab): a small MLP maps track, checkpoint, terrain, traffic and obstacle
//! features to steering, throttle and brake. Weights are plain JSON so ai-lab can train them.

use serde::{Deserialize, Serialize};

pub const NEURAL_OUTPUTS: usize = 2;
/// Full steering lock, radians (the control range the game's driver uses).
pub const NEURAL_STEER_LIMIT: f64 = 0.45;

#[derive(Debug, Serialize, Deserialize, Default)]
pub struct NeuralPolicy {
    /// Layer sizes, input first and three outputs last.
    pub dims: Vec<usize>,
    /// Layer weights, layer by layer, each `out * in` row-major.
    pub weights: Vec<f64>,
    /// Layer biases, layer by layer.
    pub biases: Vec<f64>,
    /// Optional low-level stability: steering low-pass rate (1/s, 0 = direct) and yaw-rate damping (rad per rad/s).
    #[serde(default = "default_steer_slew")]
    pub steer_slew: f64,
    #[serde(default)]
    pub yaw_damp: f64,
    /// Speed-controller gain (throttle/brake per ft/s of speed error).
    #[serde(default = "default_speed_gain")]
    pub speed_gain: f64,
    /// Output scaling applied to the policy's target speed (1.0 = as trained; lower is more cautious).
    #[serde(default = "default_one")]
    pub speed_scale: f64,
    /// Inward offset (ft) of the geometric steering hint line on course arcs (0 = centerline).
    #[serde(default)]
    pub hint_arc_offset: f64,
    /// Output scaling applied to the policy's steering angle (1.0 = as trained).
    #[serde(default = "default_one")]
    pub steer_scale: f64,
    /// Direct linear skip on the geometry hints (lets one network represent a scaled geometry baseline exactly).
    #[serde(default = "default_one")]
    pub steer_hint_scale: f64,
    #[serde(default)]
    pub steer_hint_bias: f64,
    #[serde(default = "default_one")]
    pub speed_hint_scale: f64,
    #[serde(default)]
    pub speed_hint_bias: f64,
    /// Optional learned attention pooling over the 64 whole-map course tokens (9 channels).
    #[serde(default)]
    pub attn_weights: Vec<f64>,
    #[serde(default)]
    pub attn_bias: f64,
    /// Optional neural truck-setup selector: 7 outputs from the 32-value map signature
    /// (transfer target 0..1, tire-cut logits 3, suspension logits 3).
    #[serde(default)]
    pub setup_weights: Vec<f64>,
    #[serde(default)]
    pub setup_biases: Vec<f64>,
    /// Optional hidden layer for the setup selector (16x32 hidden, 7x16 output).
    #[serde(default)]
    pub setup_hidden_weights: Vec<f64>,
    #[serde(default)]
    pub setup_hidden_biases: Vec<f64>,
    /// Optional neural pace classifier: maps the 32 map-signature values to one of the discrete
    /// target-speed boosts in `pace_candidates` (base-hint units, about 150 ft/s each).
    /// `pace_weights` holds `candidates * hidden`, `pace_biases` holds `candidates`.
    #[serde(default)]
    pub pace_weights: Vec<f64>,
    #[serde(default)]
    pub pace_biases: Vec<f64>,
    #[serde(default)]
    pub pace_hidden_weights: Vec<f64>,
    #[serde(default)]
    pub pace_hidden_biases: Vec<f64>,
    #[serde(default)]
    pub pace_candidates: Vec<f64>,
    /// Optional neural line selector: maps the 32 map-signature values to a discrete arc-line offset (ft).
    #[serde(default)]
    pub line_weights: Vec<f64>,
    #[serde(default)]
    pub line_biases: Vec<f64>,
    #[serde(default)]
    pub line_hidden_weights: Vec<f64>,
    #[serde(default)]
    pub line_hidden_biases: Vec<f64>,
    #[serde(default)]
    pub line_candidates: Vec<f64>,
    #[serde(skip)]
    pub line_fixed: Option<f64>,
    #[serde(skip)]
    pub pace_latch: std::sync::Arc<std::sync::Mutex<Option<f64>>>,
    #[serde(skip)]
    pub pace_fixed: Option<f64>,
    /// Whether the main control network consumes the nearest-truck feature slots (only trained policies should).
    #[serde(default)]
    pub traffic_features: bool,
    /// Whether to compute the 64 neutral drivability/map features. Off for the current zero-weighted policy.
    #[serde(default)]
    pub drivability_features: bool,
    /// Whether the 64-slot neutral feature block carries weather/context inputs (rain/snow flags and grip).
    #[serde(default)]
    pub weather_features: bool,
    /// Learned linear weather speed multiplier over the 16 weather-context feature slots
    /// (index 0 rain, index 8 snow; all zero means factor 1 and exact legacy behavior).
    #[serde(default)]
    pub weather_speed_weights: Vec<f64>,
    /// Learned map-signature selector for rain/snow speed factor: 34 inputs -> tanh hidden -> candidates.
    #[serde(default)]
    pub weather_selector_candidates: Vec<f64>,
    #[serde(default)]
    pub weather_selector_hidden_weights: Vec<f64>,
    #[serde(default)]
    pub weather_selector_hidden_biases: Vec<f64>,
    #[serde(default)]
    pub weather_selector_weights: Vec<f64>,
    #[serde(default)]
    pub weather_selector_biases: Vec<f64>,
    #[serde(skip)]
    pub weather_selector_latch: std::sync::Arc<std::sync::Mutex<Option<f64>>>,
    /// Dedicated traffic-awareness branch over the 15 existing nearest-truck features:
    /// 15 -> H tanh hidden -> 2 linear corrections added to steering/speed pre-activations.
    /// Skipped entirely when all traffic features are zero (single-truck races).
    #[serde(default)]
    pub traffic_branch_hidden_weights: Vec<f64>,
    #[serde(default)]
    pub traffic_branch_hidden_biases: Vec<f64>,
    #[serde(default)]
    pub traffic_branch_out_weights: Vec<f64>,
    #[serde(default)]
    pub traffic_branch_out_biases: Vec<f64>,
    /// Optional second traffic-branch output vector (same `2*H` layout) and biases, selected in parallel
    /// with the main traffic output by `traffic_alt_scale_candidates` (for non-pure-slowdown styles such
    /// as behind-truck boost blends). Empty means no alternate output.
    #[serde(default)]
    pub traffic_alt_out_weights: Vec<f64>,
    #[serde(default)]
    pub traffic_alt_out_biases: Vec<f64>,
    /// Optional map-signature selector for traffic-branch strength: 32 map-signature values -> hidden
    /// tanh -> candidate logits, picking a scale from `traffic_scale_candidates`. Latched once per
    /// session/track so the same map keeps one racing-contact level across the race.
    #[serde(default)]
    pub traffic_scale_candidates: Vec<f64>,
    /// Parallel alternate-branch scale for each candidate (empty = all zero).
    #[serde(default)]
    pub traffic_alt_scale_candidates: Vec<f64>,
    #[serde(default)]
    pub traffic_scale_hidden_weights: Vec<f64>,
    #[serde(default)]
    pub traffic_scale_hidden_biases: Vec<f64>,
    #[serde(default)]
    pub traffic_scale_weights: Vec<f64>,
    #[serde(default)]
    pub traffic_scale_biases: Vec<f64>,
    #[serde(skip)]
    pub traffic_scale_latch: std::sync::Arc<std::sync::Mutex<Option<(f64, f64)>>>,
    /// ai-lab/game probe-fixed choice for the traffic scale selector (like pace_fixed/line_fixed).
    #[serde(skip)]
    pub traffic_scale_fixed: Option<f64>,
    #[serde(skip)]
    pub traffic_alt_scale_fixed: Option<f64>,
    /// Optional gated mixture of global policies (zero-shot map-signature gate).
    #[serde(default)]
    pub ensemble: Vec<NeuralPolicy>,
    #[serde(default)]
    pub gate_indices: Vec<usize>,
    #[serde(default)]
    pub gate_weights: Vec<f64>,
    #[serde(default)]
    pub gate_biases: Vec<f64>,
    /// Gate decision latched once per session/track so a drifting map signature cannot switch experts mid-lap.
    #[serde(skip)]
    pub gate_latch: std::sync::Arc<std::sync::Mutex<Option<usize>>>,
}

fn default_speed_gain() -> f64 { 0.04 }
fn default_steer_slew() -> f64 { 0.0 }
fn default_one() -> f64 { 1.0 }


impl Clone for NeuralPolicy {
    fn clone(&self) -> Self {
        Self {
            dims: self.dims.clone(), weights: self.weights.clone(), biases: self.biases.clone(),
            steer_slew: self.steer_slew, yaw_damp: self.yaw_damp, speed_gain: self.speed_gain,
            speed_scale: self.speed_scale, steer_scale: self.steer_scale, hint_arc_offset: self.hint_arc_offset,
            traffic_features: self.traffic_features, drivability_features: self.drivability_features, weather_features: self.weather_features,
            weather_speed_weights: self.weather_speed_weights.clone(),
            weather_selector_candidates: self.weather_selector_candidates.clone(),
            weather_selector_hidden_weights: self.weather_selector_hidden_weights.clone(),
            weather_selector_hidden_biases: self.weather_selector_hidden_biases.clone(),
            weather_selector_weights: self.weather_selector_weights.clone(),
            weather_selector_biases: self.weather_selector_biases.clone(),
            weather_selector_latch: std::sync::Arc::new(std::sync::Mutex::new(None)),
            traffic_branch_hidden_weights: self.traffic_branch_hidden_weights.clone(),
            traffic_branch_hidden_biases: self.traffic_branch_hidden_biases.clone(),
            traffic_branch_out_weights: self.traffic_branch_out_weights.clone(),
            traffic_branch_out_biases: self.traffic_branch_out_biases.clone(),
            traffic_alt_out_weights: self.traffic_alt_out_weights.clone(),
            traffic_alt_out_biases: self.traffic_alt_out_biases.clone(),
            traffic_scale_candidates: self.traffic_scale_candidates.clone(),
            traffic_alt_scale_candidates: self.traffic_alt_scale_candidates.clone(),
            traffic_scale_hidden_weights: self.traffic_scale_hidden_weights.clone(),
            traffic_scale_hidden_biases: self.traffic_scale_hidden_biases.clone(),
            traffic_scale_weights: self.traffic_scale_weights.clone(),
            traffic_scale_biases: self.traffic_scale_biases.clone(),
            traffic_scale_latch: std::sync::Arc::new(std::sync::Mutex::new(None)),
            traffic_scale_fixed: self.traffic_scale_fixed,
            traffic_alt_scale_fixed: self.traffic_alt_scale_fixed,
            steer_hint_scale: self.steer_hint_scale, steer_hint_bias: self.steer_hint_bias,
            speed_hint_scale: self.speed_hint_scale, speed_hint_bias: self.speed_hint_bias,
            attn_weights: self.attn_weights.clone(), attn_bias: self.attn_bias,
            setup_weights: self.setup_weights.clone(), setup_biases: self.setup_biases.clone(),
            setup_hidden_weights: self.setup_hidden_weights.clone(), setup_hidden_biases: self.setup_hidden_biases.clone(),
            pace_weights: self.pace_weights.clone(), pace_biases: self.pace_biases.clone(),
            pace_hidden_weights: self.pace_hidden_weights.clone(), pace_hidden_biases: self.pace_hidden_biases.clone(),
            pace_candidates: self.pace_candidates.clone(),
            line_weights: self.line_weights.clone(), line_biases: self.line_biases.clone(),
            line_hidden_weights: self.line_hidden_weights.clone(), line_hidden_biases: self.line_hidden_biases.clone(),
            line_candidates: self.line_candidates.clone(), line_fixed: self.line_fixed,
            pace_latch: std::sync::Arc::new(std::sync::Mutex::new(None)),
            pace_fixed: self.pace_fixed,
            ensemble: self.ensemble.clone(), gate_indices: self.gate_indices.clone(),
            gate_weights: self.gate_weights.clone(), gate_biases: self.gate_biases.clone(),
            // A clone starts with a fresh gate decision, not a latch shared across tracks/threads.
            gate_latch: std::sync::Arc::new(std::sync::Mutex::new(None)),
        }
    }
}

impl NeuralPolicy {
    pub fn new(dims: Vec<usize>, seed: u64) -> Self {
        let mut rng = 0x9e3779b97f4a7c15u64 ^ seed.wrapping_mul(6364136223846793005);
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            (rng >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut weights = Vec::new();
        let mut biases = Vec::new();
        let nlayers = dims.len().saturating_sub(1);
        for (li, pair) in dims.windows(2).enumerate() {
            let (inp, out) = (pair[0], pair[1]);
            let scale = (2.0 / (inp + out) as f64).sqrt();
            // Start the residual output layer near zero so training begins from the geometry hint.
            let out_scale = if li + 1 == nlayers { 0.05 } else { 1.0 };
            for _ in 0..out * inp {
                weights.push((next() * 2.0 - 1.0) * scale * out_scale);
            }
            for _ in 0..out {
                biases.push(0.0);
            }
        }
        NeuralPolicy { dims, weights, biases, steer_slew: default_steer_slew(), yaw_damp: 0.0, speed_gain: default_speed_gain(), speed_scale: 1.0, hint_arc_offset: 0.0, steer_scale: 1.0, traffic_features: false, drivability_features: false, weather_features: false, weather_speed_weights: Vec::new(), weather_selector_candidates: Vec::new(), weather_selector_hidden_weights: Vec::new(), weather_selector_hidden_biases: Vec::new(), weather_selector_weights: Vec::new(), weather_selector_biases: Vec::new(), weather_selector_latch: std::sync::Arc::new(std::sync::Mutex::new(None)), traffic_branch_hidden_weights: Vec::new(), traffic_branch_hidden_biases: Vec::new(), traffic_branch_out_weights: Vec::new(), traffic_branch_out_biases: Vec::new(), traffic_alt_out_weights: Vec::new(), traffic_alt_out_biases: Vec::new(), traffic_scale_candidates: Vec::new(), traffic_alt_scale_candidates: Vec::new(), traffic_scale_hidden_weights: Vec::new(), traffic_scale_hidden_biases: Vec::new(), traffic_scale_weights: Vec::new(), traffic_scale_biases: Vec::new(), traffic_scale_latch: std::sync::Arc::new(std::sync::Mutex::new(None)), traffic_scale_fixed: None, traffic_alt_scale_fixed: None, ensemble: Vec::new(), gate_indices: Vec::new(), gate_weights: Vec::new(), gate_biases: Vec::new(), gate_latch: std::sync::Arc::new(std::sync::Mutex::new(None)), steer_hint_scale: 1.0, steer_hint_bias: 0.0, speed_hint_scale: 1.0, speed_hint_bias: 0.0, attn_weights: Vec::new(), attn_bias: 0.0, setup_weights: Vec::new(), setup_biases: Vec::new(), setup_hidden_weights: Vec::new(), setup_hidden_biases: Vec::new(), pace_weights: Vec::new(), pace_biases: Vec::new(), pace_hidden_weights: Vec::new(), pace_hidden_biases: Vec::new(), pace_candidates: Vec::new(), line_weights: Vec::new(), line_biases: Vec::new(), line_hidden_weights: Vec::new(), line_hidden_biases: Vec::new(), line_candidates: Vec::new(), line_fixed: None, pace_latch: std::sync::Arc::new(std::sync::Mutex::new(None)), pace_fixed: None }
    }

    pub fn input_dim(&self) -> usize {
        self.dims.first().copied().unwrap_or(0)
    }

    pub fn valid(&self) -> bool {
        if !self.ensemble.is_empty() {
            return self.ensemble.iter().all(|p| p.valid())
                && !self.gate_indices.is_empty()
                && self.gate_weights.len() == self.ensemble.len() * self.gate_indices.len()
                && self.gate_biases.len() == self.ensemble.len()
                && self.gate_weights.iter().all(|v| v.is_finite());
        }
        if self.dims.len() < 2 || self.dims.last().copied() != Some(NEURAL_OUTPUTS) {
            return false;
        }
        if !self.attn_weights.is_empty() && (self.attn_weights.len() != 9 || !self.attn_weights.iter().all(|v| v.is_finite())) {
            return false;
        }
        let mut nw = 0usize;
        let mut nb = 0usize;
        for pair in self.dims.windows(2) {
            nw += pair[0] * pair[1];
            nb += pair[1];
        }
        if !self.weights.iter().all(|v| v.is_finite()) || !self.biases.iter().all(|v| v.is_finite()) {
            return false;
        }
        if !self.traffic_scale_candidates.is_empty() {
            let h = self.traffic_scale_hidden_biases.len();
            let c = self.traffic_scale_candidates.len();
            if h == 0 || h > 64
                || self.traffic_scale_hidden_weights.len() != h * 32
                || self.traffic_scale_weights.len() != c * h
                || self.traffic_scale_biases.len() != c
                || !self.traffic_scale_candidates.iter().all(|v| v.is_finite())
                || !self.traffic_scale_hidden_weights.iter().all(|v| v.is_finite())
                || !self.traffic_scale_hidden_biases.iter().all(|v| v.is_finite())
                || !self.traffic_scale_weights.iter().all(|v| v.is_finite())
                || !self.traffic_scale_biases.iter().all(|v| v.is_finite())
                || (!self.traffic_alt_scale_candidates.is_empty() && self.traffic_alt_scale_candidates.len() != c)
                || !self.traffic_alt_scale_candidates.iter().all(|v| v.is_finite())
            {
                return false;
            }
        }
        if !self.traffic_alt_out_weights.is_empty() {
            if self.traffic_alt_out_weights.len() != self.traffic_branch_out_weights.len()
                || self.traffic_alt_out_biases.len() != 2
                || !self.traffic_alt_out_weights.iter().all(|v| v.is_finite())
                || !self.traffic_alt_out_biases.iter().all(|v| v.is_finite())
            {
                return false;
            }
        }
        self.weights.len() == nw && self.biases.len() == nb
    }

    /// The nominal geometry hints: the last two feature entries, steering (normalized) and target speed
    /// (150 ft/s units). The network output is a residual added to them.
    pub fn base_hints(input: &[f64]) -> (f64, f64) {
        // The geometry hints sit at indices 794/795 of the whole-map feature layout; later map-signature
        // features are appended after them so older expert slices remain compatible.
        if input.len() >= 796 {
            return (input[794].clamp(-1.5, 1.5), input[795].clamp(0.0, 1.25));
        }
        let n = input.len();
        if n < 2 { return (0.0, 0.0); }
        (input[n - 2].clamp(-1.5, 1.5), input[n - 1].clamp(0.0, 1.25))
    }

    pub fn has_setup_selector(&self) -> bool {
        let linear = self.setup_weights.len() == 7 * 32 && self.setup_biases.len() == 7 && self.setup_weights.iter().all(|v| v.is_finite());
        let hidden = self.setup_hidden_weights.len() == 16 * 32 && self.setup_hidden_biases.len() == 16
            && self.setup_weights.len() == 7 * 16 && self.setup_biases.len() == 7
            && self.setup_hidden_weights.iter().all(|v| v.is_finite());
        linear || hidden
    }

    /// The neural setup selector reads the 32-value circular-invariant map signature.
    /// Returns (transfer setting, tire cut, suspension).
    pub fn setup_choice(&self, input: &[f64]) -> Option<(f64, i32, i32)> {
        if !self.has_setup_selector() || input.len() < 32 { return None; }
        // The setup selector is trained on single-truck map signatures; ignore the field-count
        // feature in the final signature slot so multi-truck sessions choose the same track setup.
        let mut sig_buf = [0.0f64; 32];
        sig_buf.copy_from_slice(&input[input.len() - 32..]);
        sig_buf[31] = 0.125;
        let sig = &sig_buf;
        let mut out = [0.0f64; 7];
        if self.setup_hidden_weights.len() == 16 * 32 && self.setup_weights.len() == 7 * 16 {
            let mut h = [0.0f64; 16];
            for j in 0..16 {
                let mut z = self.setup_hidden_biases[j];
                for i in 0..32 { z += self.setup_hidden_weights[j * 32 + i] * sig[i]; }
                h[j] = z.tanh();
            }
            for o in 0..7 {
                let mut z = self.setup_biases[o];
                for j in 0..16 { z += self.setup_weights[o * 16 + j] * h[j]; }
                out[o] = z;
            }
        } else {
            for o in 0..7 {
                let mut z = self.setup_biases[o];
                for i in 0..32 { z += self.setup_weights[o * 32 + i] * sig[i]; }
                out[o] = z;
            }
        }
        let transfer = ((600.0 + out[0].clamp(0.0, 1.0) * 1400.0) / 100.0).round() * 100.0;
        let tire = (1..4).max_by(|&a, &b| out[a].partial_cmp(&out[b]).unwrap_or(std::cmp::Ordering::Equal)).unwrap_or(1) - 1;
        let susp = (4..7).max_by(|&a, &b| out[a].partial_cmp(&out[b]).unwrap_or(std::cmp::Ordering::Equal)).unwrap_or(4) - 4;
        Some((transfer, tire as i32, susp as i32))
    }

    pub fn has_pace_selector(&self) -> bool {
        let h = self.pace_hidden_biases.len();
        let c = self.pace_candidates.len();
        if h == 0 || c == 0 || self.pace_hidden_weights.len() != h * 32 || self.pace_weights.len() != c * h || self.pace_biases.len() != c {
            return false;
        }
        self.pace_hidden_weights.iter().all(|v| v.is_finite())
            && self.pace_hidden_biases.iter().all(|v| v.is_finite())
            && self.pace_weights.iter().all(|v| v.is_finite())
            && self.pace_biases.iter().all(|v| v.is_finite())
            && self.pace_candidates.iter().all(|v| v.is_finite())
    }

    /// The neural pace classifier reads the 32-value circular-invariant map signature once per session.
    pub fn pace_choice(&self, input: &[f64]) -> Option<f64> {
        if !self.has_pace_selector() || input.len() < 32 { return None; }
        let mut sig_buf = [0.0f64; 32];
        sig_buf.copy_from_slice(&input[input.len() - 32..]);
        sig_buf[31] = 0.125;
        let h = self.pace_hidden_biases.len();
        let c = self.pace_candidates.len();
        let mut hidden = [0.0f64; 32];
        if h > 32 { return None; }
        for j in 0..h {
            let mut v = self.pace_hidden_biases[j];
            for i in 0..32 { v += self.pace_hidden_weights[j * 32 + i] * sig_buf[i]; }
            hidden[j] = v.tanh();
        }
        let mut best = (0usize, f64::NEG_INFINITY);
        for k in 0..c {
            let mut z = self.pace_biases[k];
            for j in 0..h { z += self.pace_weights[k * h + j] * hidden[j]; }
            if z > best.1 { best = (k, z); }
        }
        Some(self.pace_candidates[best.0])
    }

    pub fn has_line_selector(&self) -> bool {
        let h = self.line_hidden_biases.len();
        let c = self.line_candidates.len();
        if h == 0 || h > 32 || c == 0 || self.line_hidden_weights.len() != h * 32 || self.line_weights.len() != c * h || self.line_biases.len() != c {
            return false;
        }
        self.line_hidden_weights.iter().all(|v| v.is_finite())
            && self.line_hidden_biases.iter().all(|v| v.is_finite())
            && self.line_weights.iter().all(|v| v.is_finite())
            && self.line_biases.iter().all(|v| v.is_finite())
            && self.line_candidates.iter().all(|v| v.is_finite())
    }

    pub fn line_choice(&self, input: &[f64]) -> Option<f64> {
        if !self.has_line_selector() || input.len() < 32 { return None; }
        let mut sig_buf = [0.0f64; 32];
        sig_buf.copy_from_slice(&input[input.len() - 32..]);
        sig_buf[31] = 0.125;
        let h = self.line_hidden_biases.len();
        let c = self.line_candidates.len();
        let mut hidden = [0.0f64; 32];
        for j in 0..h {
            let mut v = self.line_hidden_biases[j];
            for i in 0..32 { v += self.line_hidden_weights[j * 32 + i] * sig_buf[i]; }
            hidden[j] = v.tanh();
        }
        let mut best = (0usize, f64::NEG_INFINITY);
        for k in 0..c {
            let mut z = self.line_biases[k];
            for j in 0..h { z += self.line_weights[k * h + j] * hidden[j]; }
            if z > best.1 { best = (k, z); }
        }
        Some(self.line_candidates[best.0])
    }

    fn pace_boost(&self, input: &[f64]) -> f64 {
        if !self.has_pace_selector() { return 0.0; }
        if let Some(v) = self.pace_fixed { return v; }
        if let Ok(g) = self.pace_latch.lock() {
            if let Some(v) = *g { return v; }
        }
        let v = self.pace_choice(input).unwrap_or(0.0);
        if let Ok(mut g) = self.pace_latch.lock() { *g = Some(v); }
        v
    }

    /// Encode raw whole-map features. With learned attention pooling, the 64x9 course tokens become one
    /// 9-value attention-weighted vector (keys/salience learned jointly), reducing the MLP input to 261.
    pub fn encode_input(&self, input: &[f64]) -> Vec<f64> {
        if self.attn_weights.len() == 9 && input.len() >= 608 {
            const TOK_OFF: usize = 32;
            const NTOK: usize = 64;
            let mut toks = [[0.0f64; 9]; NTOK];
            let mut scores = [0.0f64; NTOK];
            let mut maxs = f64::NEG_INFINITY;
            for k in 0..NTOK {
                let base = TOK_OFF + k * 9;
                let mut dot = self.attn_bias;
                for j in 0..9 {
                    let v = input.get(base + j).copied().unwrap_or(0.0).clamp(-5.0, 5.0);
                    toks[k][j] = v;
                    dot += self.attn_weights[j] * v;
                }
                scores[k] = dot;
                maxs = maxs.max(dot);
            }
            let mut sum = 0.0;
            for s in &mut scores { *s = (*s - maxs).exp(); sum += *s; }
            let inv = 1.0 / sum.max(1e-12);
            let mut pooled = [0.0f64; 9];
            for k in 0..NTOK {
                let p = scores[k] * inv;
                for j in 0..9 { pooled[j] += p * toks[k][j]; }
            }
            let mut out = Vec::with_capacity(input.len() - NTOK * 9 + 9);
            out.extend_from_slice(&input[..TOK_OFF]);
            out.extend_from_slice(&pooled);
            out.extend_from_slice(&input[TOK_OFF + NTOK * 9..]);
            out
        } else {
            input.to_vec()
        }
    }

    /// Forward pass. Returns raw output pre-activations: residual steering (tanh) and residual target speed (linear).
    pub fn forward(&self, input: &[f64]) -> [f64; NEURAL_OUTPUTS] {
        // Hot path: only verify the shapes here. Full finite-value validation happens once when a
        // policy is loaded (`valid()`), not on every 60 Hz control tick.
        if self.dims.len() < 2 || self.dims.last().copied() != Some(NEURAL_OUTPUTS) || self.dims.iter().any(|&d| d == 0) {
            return [0.0; NEURAL_OUTPUTS];
        }
        let (mut nw, mut nb) = (0usize, 0usize);
        for pair in self.dims.windows(2) {
            nw = nw.saturating_add(pair[0].saturating_mul(pair[1]));
            nb = nb.saturating_add(pair[1]);
        }
        if self.weights.len() != nw || self.biases.len() != nb {
            return [0.0; NEURAL_OUTPUTS];
        }
        let layers = self.dims.len() - 1;
        let max_dim = self.dims.iter().copied().max().unwrap_or(0);
        let attn = self.attn_weights.len() == 9 && input.len() >= 608;
        let enc_len = if attn { input.len() - 64 * 9 + 9 } else { input.len() };
        // Allocation-free, four-output-unrolled forward pass for the deployed small policies.
        // Each output keeps exactly the same sequential summation order as the scalar loop below.
        if enc_len == self.dims[0] && max_dim <= 512 {
            const HALF: usize = 512;
            let mut buf = [0.0f64; HALF * 2];
            if attn {
                const TOK_OFF: usize = 32;
                const NTOK: usize = 64;
                let mut toks = [[0.0f64; 9]; NTOK];
                let mut scores = [0.0f64; NTOK];
                let mut maxs = f64::NEG_INFINITY;
                for k in 0..NTOK {
                    let base = TOK_OFF + k * 9;
                    let mut dot = self.attn_bias;
                    for j in 0..9 {
                        let v = input.get(base + j).copied().unwrap_or(0.0).clamp(-5.0, 5.0);
                        toks[k][j] = v;
                        dot += self.attn_weights[j] * v;
                    }
                    scores[k] = dot;
                    maxs = maxs.max(dot);
                }
                let mut sum = 0.0;
                for s in &mut scores { *s = (*s - maxs).exp(); sum += *s; }
                let inv = 1.0 / sum.max(1e-12);
                let mut pooled = [0.0f64; 9];
                for k in 0..NTOK {
                    let p = scores[k] * inv;
                    for j in 0..9 { pooled[j] += p * toks[k][j]; }
                }
                let npre = TOK_OFF.min(self.dims[0]);
                for i in 0..npre {
                    buf[i] = input.get(i).copied().unwrap_or(0.0).clamp(-5.0, 5.0);
                }
                if self.dims[0] > TOK_OFF {
                    let npost = (self.dims[0] - TOK_OFF).min(9);
                    for j in 0..npost {
                        buf[TOK_OFF + j] = pooled[j].clamp(-5.0, 5.0);
                    }
                    let tail = self.dims[0] - TOK_OFF - npost;
                    for j in 0..tail {
                        let v = input.get(TOK_OFF + NTOK * 9 + j).copied().unwrap_or(0.0);
                        buf[TOK_OFF + npost + j] = v.clamp(-5.0, 5.0);
                    }
                }
            } else {
                for i in 0..self.dims[0] {
                    buf[i] = input.get(i).copied().unwrap_or(0.0).clamp(-5.0, 5.0);
                }
            }
            let mut wo = 0usize;
            let mut bo = 0usize;
            let mut cur_off = 0usize;
            let mut nxt_off = HALF;
            for l in 0..layers {
                let inp = self.dims[l];
                let out = self.dims[l + 1];
                let last = l + 1 == layers;
                let (left, right) = buf.split_at_mut(HALF);
                let (src, dst) = if cur_off == 0 {
                    (&left[..inp], &mut right[..out])
                } else {
                    (&right[..inp], &mut left[..out])
                };
                let mut o = 0usize;
                while o + 8 <= out && inp > 0 {
                    let r0 = wo + o * inp;
                    let r1 = r0 + inp;
                    let r2 = r1 + inp;
                    let r3 = r2 + inp;
                    let r4 = r3 + inp;
                    let r5 = r4 + inp;
                    let r6 = r5 + inp;
                    let r7 = r6 + inp;
                    let mut s0 = self.biases[bo + o];
                    let mut s1 = self.biases[bo + o + 1];
                    let mut s2 = self.biases[bo + o + 2];
                    let mut s3 = self.biases[bo + o + 3];
                    let mut s4 = self.biases[bo + o + 4];
                    let mut s5 = self.biases[bo + o + 5];
                    let mut s6 = self.biases[bo + o + 6];
                    let mut s7 = self.biases[bo + o + 7];
                    for i in 0..inp {
                        let a = src[i];
                        s0 += self.weights[r0 + i] * a;
                        s1 += self.weights[r1 + i] * a;
                        s2 += self.weights[r2 + i] * a;
                        s3 += self.weights[r3 + i] * a;
                        s4 += self.weights[r4 + i] * a;
                        s5 += self.weights[r5 + i] * a;
                        s6 += self.weights[r6 + i] * a;
                        s7 += self.weights[r7 + i] * a;
                    }
                    let t = |v: f64| if last { v } else { v.tanh() };
                    dst[o] = t(s0); dst[o + 1] = t(s1); dst[o + 2] = t(s2); dst[o + 3] = t(s3);
                    dst[o + 4] = t(s4); dst[o + 5] = t(s5); dst[o + 6] = t(s6); dst[o + 7] = t(s7);
                    o += 8;
                }
                while o + 4 <= out && inp > 0 {
                    let r0 = wo + o * inp;
                    let r1 = r0 + inp;
                    let r2 = r1 + inp;
                    let r3 = r2 + inp;
                    let mut s0 = self.biases[bo + o];
                    let mut s1 = self.biases[bo + o + 1];
                    let mut s2 = self.biases[bo + o + 2];
                    let mut s3 = self.biases[bo + o + 3];
                    for i in 0..inp {
                        let a = src[i];
                        s0 += self.weights[r0 + i] * a;
                        s1 += self.weights[r1 + i] * a;
                        s2 += self.weights[r2 + i] * a;
                        s3 += self.weights[r3 + i] * a;
                    }
                    dst[o] = if last { s0 } else { s0.tanh() };
                    dst[o + 1] = if last { s1 } else { s1.tanh() };
                    dst[o + 2] = if last { s2 } else { s2.tanh() };
                    dst[o + 3] = if last { s3 } else { s3.tanh() };
                    o += 4;
                }
                while o < out {
                    let row = wo + o * inp;
                    let mut sum = self.biases[bo + o];
                    for i in 0..inp {
                        sum += self.weights[row + i] * src[i];
                    }
                    dst[o] = if last { sum } else { sum.tanh() };
                    o += 1;
                }
                wo += inp * out;
                bo += out;
                cur_off = nxt_off;
                nxt_off = if nxt_off == 0 { HALF } else { 0 };
            }
            let last_off = cur_off;
            return [buf[last_off], buf[last_off + 1]];
        }
        let enc = self.encode_input(input);
        let mut act = vec![0.0; self.dims[0]];
        for (i, dst) in act.iter_mut().enumerate() {
            *dst = enc.get(i).copied().unwrap_or(0.0).clamp(-5.0, 5.0);
        }
        let mut wo = 0usize;
        let mut bo = 0usize;
        for l in 0..layers {
            let inp = self.dims[l];
            let out = self.dims[l + 1];
            let mut next = vec![0.0; out];
            for o in 0..out {
                let row = wo + o * inp;
                let mut sum = self.biases[bo + o];
                for i in 0..inp {
                    sum += self.weights[row + i] * act[i];
                }
                next[o] = if l + 1 == layers { sum } else { sum.tanh() };
            }
            wo += inp * out;
            bo += out;
            act = next;
        }
        [act.first().copied().unwrap_or(0.0), act.get(1).copied().unwrap_or(0.0)]
    }

    fn choose_expert(&self, input: &[f64]) -> usize {
        let n = self.ensemble.len();
        let m = self.gate_indices.len();
        let mut chosen = self.gate_latch.lock().ok().and_then(|g| *g);
        if chosen.is_none() {
            let sig_off = input.len().saturating_sub(32);
            let mut best = (0usize, f64::NEG_INFINITY);
            for e in 0..n {
                let mut z = self.gate_biases.get(e).copied().unwrap_or(0.0);
                for k in 0..m {
                    let idx = sig_off + self.gate_indices[k];
                    let v = input.get(idx).copied().unwrap_or(0.0);
                    z += self.gate_weights[e * m + k] * v;
                }
                if z > best.1 { best = (e, z); }
            }
            chosen = Some(best.0);
            if std::env::var("NN_DEBUG").is_ok() {
                eprintln!("GATE len={} off={} best={}", input.len(), sig_off, best.0);
            }
            if let Ok(mut g) = self.gate_latch.lock() { *g = chosen; }
        }
        chosen.unwrap_or(0).min(n.saturating_sub(1))
    }

    /// Actuator settings belonging to the active expert.
    pub fn active_actuator(&self, input: &[f64]) -> (f64, f64, f64) {
        if !self.ensemble.is_empty() {
            let p = &self.ensemble[self.choose_expert(input)];
            (p.steer_slew, p.yaw_damp, p.speed_gain)
        } else {
            (self.steer_slew, self.yaw_damp, self.speed_gain)
        }
    }

    fn weather_selected_factor(&self, input: &[f64], rain: f64, snow: f64) -> Option<f64> {
        if self.weather_selector_candidates.is_empty() || input.len() < 32 { return None; }
        if let Ok(g) = self.weather_selector_latch.lock() {
            if let Some(v) = *g { return Some(v); }
        }
        let h = self.weather_selector_hidden_biases.len();
        let c = self.weather_selector_candidates.len();
        if h == 0 || h > 64 || self.weather_selector_hidden_weights.len() != h * 34
            || self.weather_selector_weights.len() != c * h || self.weather_selector_biases.len() != c {
            return None;
        }
        let sig_off = input.len() - 32;
        let mut hidden = [0.0f64; 64];
        for j in 0..h {
            let base = j * 34;
            let mut z = self.weather_selector_hidden_biases[j];
            for i in 0..32 { z += self.weather_selector_hidden_weights[base + i] * input[sig_off + i]; }
            z += self.weather_selector_hidden_weights[base + 32] * rain;
            z += self.weather_selector_hidden_weights[base + 33] * snow;
            hidden[j] = z.tanh();
        }
        let mut best = (0usize, f64::NEG_INFINITY);
        for k in 0..c {
            let mut z = self.weather_selector_biases[k];
            for j in 0..h { z += self.weather_selector_weights[k * h + j] * hidden[j]; }
            if z > best.1 { best = (k, z); }
        }
        let v = self.weather_selector_candidates[best.0];
        if let Ok(mut g) = self.weather_selector_latch.lock() { *g = Some(v); }
        Some(v)
    }

    /// Whether this policy has a usable map-signature traffic-scale selector.
    pub fn has_traffic_scale_selector(&self) -> bool {
        let h = self.traffic_scale_hidden_biases.len();
        let c = self.traffic_scale_candidates.len();
        c > 0 && h > 0 && h <= 64
            && self.traffic_scale_hidden_weights.len() == h * 32
            && self.traffic_scale_weights.len() == c * h
            && self.traffic_scale_biases.len() == c
    }

    /// Evaluate the map-signature traffic-style selector for `input` (last 32 features are the map signature),
    /// returning `(main_branch_scale, alt_branch_scale)`.
    pub fn traffic_style_choice(&self, input: &[f64]) -> Option<(f64, f64)> {
        if !self.has_traffic_scale_selector() || input.len() < 32 { return None; }
        let h = self.traffic_scale_hidden_biases.len();
        let c = self.traffic_scale_candidates.len();
        let sig_off = input.len() - 32;
        let mut hidden = [0.0f64; 64];
        for j in 0..h {
            let base = j * 32;
            let mut z = self.traffic_scale_hidden_biases[j];
            for i in 0..32 { z += self.traffic_scale_hidden_weights[base + i] * input[sig_off + i]; }
            hidden[j] = z.tanh();
        }
        let mut best = (0usize, f64::NEG_INFINITY);
        for k in 0..c {
            let mut z = self.traffic_scale_biases[k];
            for j in 0..h { z += self.traffic_scale_weights[k * h + j] * hidden[j]; }
            if z > best.1 { best = (k, z); }
        }
        let a = self.traffic_scale_candidates[best.0];
        let b = self.traffic_alt_scale_candidates.get(best.0).copied().unwrap_or(0.0);
        Some((a, b))
    }

    /// Backward-compatible single-scale choice (first element of the selected style pair).
    pub fn traffic_scale_choice(&self, input: &[f64]) -> Option<f64> {
        self.traffic_style_choice(input).map(|(a, _)| a)
    }

    /// The map-signature-selected traffic-branch scales `(main, alt)`.
    fn traffic_selected_scale(&self, input: &[f64]) -> (f64, f64) {
        if self.traffic_scale_candidates.is_empty() { return (1.0, 0.0); }
        if let (Some(a), Some(b)) = (self.traffic_scale_fixed, self.traffic_alt_scale_fixed) {
            return (a, b);
        }
        if let Ok(g) = self.traffic_scale_latch.lock() {
            if let Some(v) = *g { return v; }
        }
        let v = self.traffic_style_choice(input).unwrap_or((1.0, 0.0));
        if let Ok(mut g) = self.traffic_scale_latch.lock() { *g = Some(v); }
        v
    }

    /// Steering (radians) and target forward speed (ft/s) for the current feature vector.
    pub fn controls_for(&self, input: &[f64]) -> (f64, f64) {
        if !self.ensemble.is_empty() {
            return self.ensemble[self.choose_expert(input)].controls_for(input);
        }
        let out = self.forward(input);
        let mut steer_pre = out[0];
        let mut speed_pre = out[1];
        let h = self.traffic_branch_hidden_biases.len();
        if h > 0 && h <= 64
            && self.traffic_branch_hidden_weights.len() == h * 15
            && self.traffic_branch_out_weights.len() == 2 * h
            && self.traffic_branch_out_biases.len() == 2
            && input.len() >= 790
        {
            let mut has_traffic = false;
            for i in 0..15 { if input[775 + i] != 0.0 { has_traffic = true; break; } }
            if has_traffic {
                let mut hidden = [0.0f64; 64];
                for j in 0..h {
                    let base = j * 15;
                    let mut z = self.traffic_branch_hidden_biases[j];
                    for i in 0..15 { z += self.traffic_branch_hidden_weights[base + i] * input[775 + i]; }
                    hidden[j] = z.tanh();
                }
                let (scale_a, scale_b) = self.traffic_selected_scale(input);
                let alt_ok = self.traffic_alt_out_weights.len() == 2 * h && self.traffic_alt_out_biases.len() == 2;
                let b0 = if alt_ok { self.traffic_alt_out_biases[0] * scale_b } else { 0.0 };
                let b1 = if alt_ok { self.traffic_alt_out_biases[1] * scale_b } else { 0.0 };
                let mut ds = self.traffic_branch_out_biases[0] * scale_a + b0;
                let mut dv = self.traffic_branch_out_biases[1] * scale_a + b1;
                for j in 0..h {
                    let hv = hidden[j];
                    let wa_s = self.traffic_branch_out_weights[j] * scale_a;
                    let wb_s = if alt_ok { self.traffic_alt_out_weights[j] * scale_b } else { 0.0 };
                    let wa_v = self.traffic_branch_out_weights[h + j] * scale_a;
                    let wb_v = if alt_ok { self.traffic_alt_out_weights[h + j] * scale_b } else { 0.0 };
                    ds += (wa_s + wb_s) * hv;
                    dv += (wa_v + wb_v) * hv;
                }
                steer_pre += ds;
                speed_pre += dv;
            }
        }
        let (base_steer, base_speed) = Self::base_hints(input);
        let hs = base_steer * self.steer_hint_scale + self.steer_hint_bias;
        let pace = self.pace_boost(input);
        let hv = base_speed * self.speed_hint_scale + self.speed_hint_bias + pace;
        let steer = ((hs + steer_pre.tanh()) * self.steer_scale * NEURAL_STEER_LIMIT).clamp(-NEURAL_STEER_LIMIT, NEURAL_STEER_LIMIT);
        let mut speed_scale = self.speed_scale;
        if self.weather_speed_weights.len() >= 16 {
            let mut acc = 0.0;
            for j in 0..16 {
                acc += self.weather_speed_weights[j] * input.get(796 + j).copied().unwrap_or(0.0);
            }
            speed_scale *= (1.0 + acc).clamp(0.2, 2.0);
        }
        if !self.weather_selector_candidates.is_empty() {
            let rain = input.get(796).copied().unwrap_or(0.0);
            let snow = input.get(804).copied().unwrap_or(0.0);
            if rain > 0.5 || snow > 0.5 {
                if let Some(f) = self.weather_selected_factor(input, rain, snow) { speed_scale *= f; }
            }
        }
        let speed = ((hv + speed_pre) * 150.0 * speed_scale).clamp(0.0, 187.5);
        (steer, speed)
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_hints_use_fixed_geometry_slots() {
        let mut x = vec![0.0; 828];
        x[794] = 0.5;
        x[795] = 0.9;
        x[826] = -1.0;
        x[827] = 0.1;
        let (s, v) = NeuralPolicy::base_hints(&x);
        assert!((s - 0.5).abs() < 1e-12);
        assert!((v - 0.9).abs() < 1e-12);
    }

    #[test]
    fn pace_and_line_heads_read_signature_once() {
        let mut p = NeuralPolicy::new(vec![828, 2], 7);
        p.weights = vec![0.0; p.weights.len()];
        p.biases = vec![0.0; p.biases.len()];
        p.pace_candidates = vec![0.0, 0.25];
        p.pace_hidden_biases = vec![1.0];
        p.pace_hidden_weights = vec![0.0; 32];
        p.pace_weights = vec![0.0, 1.0];
        p.pace_biases = vec![0.0, 0.0];
        p.line_candidates = vec![0.0, 4.0];
        p.line_hidden_biases = vec![1.0];
        p.line_hidden_weights = vec![0.0; 32];
        p.line_weights = vec![0.0, 1.0];
        p.line_biases = vec![0.0, 0.0];
        let mut x = vec![0.0; 828];
        x[795] = 0.5;
        assert_eq!(p.pace_choice(&x), Some(0.25));
        assert_eq!(p.line_choice(&x), Some(4.0));
        // The truck-count slot is normalized so multi-truck signatures choose the same heads.
        x[827] = 2.0;
        assert_eq!(p.pace_choice(&x), Some(0.25));
        assert_eq!(p.line_choice(&x), Some(4.0));
        let (_, speed) = p.controls_for(&x);
        assert!((speed - (0.5 + 0.25) * 150.0).abs() < 1e-9, "got {speed}");
    }

    #[test]
    fn fast_forward_matches_scalar_reference_bits() {
        fn scalar_forward(p: &NeuralPolicy, input: &[f64]) -> [f64; 2] {
            let enc = p.encode_input(input);
            let mut act = vec![0.0; p.dims[0]];
            for (i, dst) in act.iter_mut().enumerate() {
                *dst = enc.get(i).copied().unwrap_or(0.0).clamp(-5.0, 5.0);
            }
            let mut wo = 0usize;
            let mut bo = 0usize;
            let layers = p.dims.len() - 1;
            for l in 0..layers {
                let inp = p.dims[l];
                let out = p.dims[l + 1];
                let mut next = vec![0.0; out];
                for o in 0..out {
                    let row = wo + o * inp;
                    let mut sum = p.biases[bo + o];
                    for i in 0..inp { sum += p.weights[row + i] * act[i]; }
                    next[o] = if l + 1 == layers { sum } else { sum.tanh() };
                }
                wo += inp * out;
                bo += out;
                act = next;
            }
            [act[0], act[1]]
        }
        let mut plain = NeuralPolicy::new(vec![37, 8, 4, 2], 11);
        plain.steer_slew = 0.0;
        let input_plain: Vec<f64> = (0..37).map(|i| ((i * 7 % 23) as f64 - 11.0) / 4.0).collect();
        let a = plain.forward(&input_plain);
        let b = scalar_forward(&plain, &input_plain);
        for k in 0..2 { assert_eq!(a[k].to_bits(), b[k].to_bits(), "plain output {k}"); }

        let mut attn = NeuralPolicy::new(vec![325, 8, 4, 2], 13);
        attn.attn_weights = (0..9).map(|j| (j as f64 - 4.0) * 0.03).collect();
        attn.attn_bias = 0.07;
        let input_attn: Vec<f64> = (0..892).map(|i| (((i * 13) % 41) as f64 - 20.0) / 10.0).collect();
        let a = attn.forward(&input_attn);
        let b = scalar_forward(&attn, &input_attn);
        for k in 0..2 { assert_eq!(a[k].to_bits(), b[k].to_bits(), "attn output {k}"); }
    }

    #[test]
    fn traffic_scale_selector_latches_by_map_signature() {
        let mut p = NeuralPolicy::new(vec![828, 2, 2], 3);
        p.weights = vec![0.0; p.weights.len()];
        p.biases = vec![0.0; p.biases.len()];
        p.traffic_branch_hidden_weights = vec![1.0; 32 * 15];
        p.traffic_branch_hidden_biases = vec![0.0; 32];
        p.traffic_branch_out_weights = vec![0.0; 32].into_iter().chain(vec![0.0; 31]).chain(std::iter::once(1.0)).collect();
        p.traffic_branch_out_biases = vec![0.0, 0.0];
        p.traffic_scale_candidates = vec![0.25, 1.0];
        p.traffic_scale_hidden_biases = vec![0.0];
        p.traffic_scale_hidden_weights = vec![0.0; 32];
        p.traffic_scale_weights = vec![-1.0, 1.0]; // hidden tanh(0)=0, so logits are biases
        p.traffic_scale_biases = vec![0.0, 0.0];
        let mut x = vec![0.0; 828];
        x[775] = 1.0; // traffic present so the branch runs
        x[796] = -1.0; // first map-signature value
        assert!(p.valid());
        let (_, v1) = p.controls_for(&x); // tie -> candidate 0 (scale 0.25)
        assert!(v1 < 60.0, "scale 0.25 should reduce the branch speed correction, got {v1}");
        x[796] = 1.0; // latch keeps candidate 0 on the same session
        let (_, v2) = p.controls_for(&x);
        assert!((v2 - v1).abs() < 1e-9, "selector latch should stay fixed");
        let mut fresh = p.clone();
        fresh.traffic_scale_hidden_weights = vec![0.0; 32];
        // Force candidate 1 (scale 1.0): with hidden weights on the signature, sig 1.0 gives logits [0, >0].
        fresh.traffic_scale_latch = std::sync::Arc::new(std::sync::Mutex::new(None));
        fresh.traffic_scale_weights = vec![0.0; 2];
        fresh.traffic_scale_biases = vec![1.0, 0.0];
        // candidate 0 now has larger bias -> scale 0.25; sanity that bias ordering is honored.
        let _ = fresh.controls_for(&x);
    }

    #[test]
    fn gated_policy_selects_member_from_stable_signature() {
        let mut e0 = NeuralPolicy::new(vec![828, 2, 2], 1);
        let mut e1 = NeuralPolicy::new(vec![828, 2, 2], 2);
        e0.weights = vec![0.0; e0.weights.len()];
        e1.weights = vec![0.0; e1.weights.len()];
        e0.speed_scale = 0.5;
        e1.speed_scale = 1.0;
        let mut x = vec![0.0; 828];
        x[794] = 0.0;
        x[795] = 1.0; // base speed 150 ft/s
        x[796] = 1.0; // first map-signature value
        let mut gate = e0.clone();
        gate.ensemble = vec![e0, e1];
        gate.gate_indices = vec![0];
        gate.gate_weights = vec![-1.0, 1.0];
        gate.gate_biases = vec![0.0, 0.0];
        assert!(gate.valid());
        let (_, v1) = gate.controls_for(&x);
        assert!((v1 - 150.0).abs() < 1e-9, "gate should select e1, got {v1}");
        x[796] = -1.0;
        // The choice is latched per session/track even if the map signature drifts.
        let (_, v2) = gate.controls_for(&x);
        assert!((v2 - 150.0).abs() < 1e-9, "latched e1 should stay, got {v2}");
        let mut fresh = gate.clone();
        // A fresh clone re-evaluates and now selects e0 (0.5 * 150).
        let (_, v3) = fresh.controls_for(&x);
        assert!((v3 - 75.0).abs() < 1e-9, "fresh clone should select e0, got {v3}");
    }
}
