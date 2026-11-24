use cdapp_lib::audio::capture::{MARK_MS, MARK_PERIOD_MS, MARK_STEP_HZ, MARK_STEPS, mark_freq};

use super::support::{ALT_MARK, ALT_TONE, MAIN_MARK, MAIN_TONE, Party, Rec, record};

#[allow(clippy::cast_precision_loss)]
fn rms(x: &[f32]) -> f64 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|&v| f64::from(v) * f64::from(v)).sum::<f64>() / x.len() as f64).sqrt()
}

#[allow(clippy::cast_precision_loss)]
fn power(seg: &[f32], f: f64) -> f64 {
    let w = 2.0 * std::f64::consts::PI * f / 48_000.0;
    let (mut re, mut im) = (0.0, 0.0);
    for (i, &v) in seg.iter().enumerate() {
        re += f64::from(v) * (w * i as f64).cos();
        im += f64::from(v) * (w * i as f64).sin();
    }
    re * re + im * im
}

fn peak(x: &[f32]) -> f64 {
    let n = x.len().min(48_000);
    if n == 0 {
        return 0.0;
    }
    let start = (x.len() - n) / 2;
    let seg = &x[start..start + n];
    (100..2000)
        .map(|f| (f64::from(f), power(seg, f64::from(f))))
        .fold((0.0, 0.0), |b, c| if c.1 > b.1 { c } else { b })
        .0
}

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn mark_delays(rec: &Rec, end_ms: f64, base: f32, mark: f32) -> Vec<f64> {
    const WIN: usize = 480;
    let x = &rec.samples;
    let t0 = end_ms - x.len() as f64 / 48.0;
    let period = MARK_PERIOD_MS as f64;
    let span = period * MARK_STEPS as f64;
    let mut out = Vec::new();
    let mut inside = false;
    for (k, seg) in x.as_chunks::<WIN>().0.iter().enumerate() {
        let b = power(seg, f64::from(base));
        let (step, m) = (0..MARK_STEPS)
            .map(|s| {
                (
                    s,
                    power(seg, f64::from(mark_freq(mark, s * MARK_PERIOD_MS))),
                )
            })
            .fold((0, 0.0), |a, c| if c.1 > a.1 { c } else { a });
        let on = m > 4.0 * b && rms(seg) > 0.01;
        if on && !inside {
            let at = t0 + (k * WIN) as f64 / 48.0;
            if let Some(d) = mark_delay(at, step, period, span) {
                out.push(d);
            }
        }
        inside = on;
    }
    out
}

#[allow(clippy::cast_precision_loss)]
fn mark_delay(at: f64, step: u64, period: f64, span: f64) -> Option<f64> {
    let sent_in_span = step as f64 * period;
    let d = (at - sent_in_span).rem_euclid(span);
    (d < span - MARK_MS as f64).then_some(d)
}

#[test]
fn mark_delay_resolves_beyond_one_period() {
    let (p, s) = (2000.0, 8000.0);
    for real in [90.0, 1879.0, 2090.0, 4100.0, 6500.0] {
        let sent: f64 = 1_000_000.0;
        let step = 1_000_000 / MARK_PERIOD_MS % MARK_STEPS;
        let d = mark_delay(sent + real, step, p, s).unwrap();
        assert!((d - real).abs() < 1e-6, "{real} -> {d}");
    }
    assert_eq!(MARK_STEPS, 4);
    let a = mark_freq(1200.0, 0);
    let b = mark_freq(1200.0, MARK_PERIOD_MS);
    assert!((b - a - MARK_STEP_HZ).abs() < f32::EPSILON);
    assert!((mark_freq(1200.0, MARK_PERIOD_MS * MARK_STEPS) - a).abs() < f32::EPSILON);
}

pub(crate) fn median(v: &mut [f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    Some(v[v.len() / 2])
}

pub(crate) async fn probe(a: &Party, b: &Party, ms: u64) -> [Option<f64>; 6] {
    let ((ra, ea), (rb, eb)) = tokio::join!(record(&a.tap, ms), record(&b.tap, ms));
    let mut da = mark_delays(&ra, ea, ALT_TONE, ALT_MARK);
    let mut db = mark_delays(&rb, eb, MAIN_TONE, MAIN_MARK);
    [
        Some(peak(&ra.samples)),
        Some(rms(&ra.samples)),
        median(&mut da),
        Some(peak(&rb.samples)),
        Some(rms(&rb.samples)),
        median(&mut db),
    ]
}

pub(crate) fn heard(f: Option<f64>, want: f32) -> bool {
    f.is_some_and(|f| (f - f64::from(want)).abs() <= 2.0)
}
