//! Two-state (frequency, frequency-rate) constant-velocity Kalman filter.
//!
//! Noise is expressed relative to the current frequency (process noise ∝ f²,
//! measurement noise ∝ f²), so the filter behaves the same in cents at any pitch.

/// Process-noise intensity (white-noise acceleration), relative to f²: the
/// frequency-rate variance grows by `Q_REL · f² · dt` per step, i.e. a glide
/// rate can wander by roughly `2·f` Hz/s over one second (about 3 oct/s at the
/// default). That tracks vibrato and portamento while smoothing measurement
/// jitter. Process noise therefore scales with f² (equal behaviour in cents).
const Q_REL: f32 = 4.0;
/// Measurement standard deviation relative to f (0.1 % ≈ 1.7 cents), matching
/// the accuracy of the IF estimate in `freq_est`.
const R_REL: f32 = 1.0e-3;
/// Initial frequency standard deviation relative to f (1 %).
const P0_F_REL: f32 = 1.0e-2;
/// Initial rate standard deviation relative to f, in Hz/s (≈ 1 oct/s).
const P0_S_REL: f32 = 1.0;

#[derive(Clone, Copy, Debug)]
pub struct Kalman2 {
    f: f32,
    fdot: f32,
    p: [[f32; 2]; 2],
    /// True when `predict` has run since the last `update`.
    predicted: bool,
}

impl Kalman2 {
    pub fn new(f_hz: f32) -> Self {
        let sf = P0_F_REL * f_hz;
        let ss = P0_S_REL * f_hz;
        Self { f: f_hz, fdot: 0.0, p: [[sf * sf, 0.0], [0.0, ss * ss]], predicted: false }
    }

    /// Advance the state by `dt_s` (a-priori estimate) and return the predicted
    /// frequency in Hz. May be called repeatedly (coasting); each call advances
    /// another `dt_s`.
    pub fn predict(&mut self, dt_s: f32) -> f32 {
        let q = Q_REL * self.f * self.f;
        let dt2 = dt_s * dt_s;
        let [[p00, p01], [_, p11]] = self.p;
        // P' = F P Fᵀ + Q with F = [[1, dt], [0, 1]] and white-noise-acceleration Q.
        let n00 = p00 + dt_s * (2.0 * p01 + dt_s * p11) + q * dt2 * dt_s / 3.0;
        let n01 = p01 + dt_s * p11 + q * dt2 * 0.5;
        let n11 = p11 + q * dt_s;
        self.p = [[n00, n01], [n01, n11]];
        self.f += self.fdot * dt_s;
        self.predicted = true;
        self.f
    }

    /// Correct with a frequency measurement. If `predict` has not run since the
    /// previous update, it is run first with `dt_s`; if it has, `dt_s` is unused.
    pub fn update(&mut self, meas_hz: f32, dt_s: f32) {
        if !self.predicted {
            self.predict(dt_s);
        }
        self.predicted = false;
        let r = (R_REL * meas_hz) * (R_REL * meas_hz);
        let [[p00, p01], [_, p11]] = self.p;
        let s = p00 + r;
        let k0 = p00 / s;
        let k1 = p01 / s;
        let innov = meas_hz - self.f;
        self.f += k0 * innov;
        self.fdot += k1 * innov;
        // Standard (I - K H) P form, with H = [1, 0]; symmetric by construction.
        let n00 = (1.0 - k0) * p00;
        let n01 = (1.0 - k0) * p01;
        let n11 = p11 - k1 * p01;
        self.p = [[n00, n01], [n01, n11.max(0.0)]];
    }

    /// Standard deviation (Hz) of the frequency estimate: the square root of the covariance's
    /// frequency term. Right after `predict` this is the predicted frequency's uncertainty
    /// (it grows with every unmatched hop); right after `update` it is the posterior's.
    pub fn freq_std(&self) -> f32 {
        self.p[0][0].max(0.0).sqrt()
    }

    pub fn freq(&self) -> f32 {
        self.f
    }

    pub fn slope(&self) -> f32 {
        self.fdot
    }
}
