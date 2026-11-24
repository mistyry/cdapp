use super::*;

#[test]
#[ignore = "需要本地降噪模块与证书"]
fn real_module_reduces_noise() {
    let wasm = std::fs::read(std::env::var("DENOISE_WASM").unwrap()).unwrap();
    let cert = std::fs::read_to_string(std::env::var("DENOISE_CERT").unwrap()).unwrap();
    prepare(&wasm).unwrap();
    set_license(Some(cert));
    let d = Denoise::default();
    d.set(true);
    d.maintain();
    let mut stage = d.stage();
    let mut seed = 1u32;
    let (mut rms_in, mut rms_out) = (0.0f64, 0.0f64);
    for k in 0..300 {
        let mut x: Vec<f32> = (0..480)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (f64::from(seed) / f64::from(u32::MAX) - 0.5) as f32 * 0.2
            })
            .collect();
        if k >= 200 {
            rms_in += x.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>();
        }
        stage.process(&mut x);
        if k >= 200 {
            rms_out += x.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>();
        }
    }
    assert!(stage.inst.is_some(), "实例未启用");
    eprintln!("输入能量 {rms_in:.3}，输出能量 {rms_out:.3}");
    assert!(rms_out < rms_in / 4.0);
}
