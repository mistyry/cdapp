#[must_use]
pub(crate) fn music_platform_icon(raw: &str) -> String {
    let lowered = raw.trim().to_ascii_lowercase();
    let key = lowered.strip_suffix(".exe").unwrap_or(&lowered).trim();
    let url = match key {
        "cloudmusic" | "网易云音乐" => {
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/cloudmusic.4e0b89baa9b4d7f6.png"
        }
        "qqmusic" | "qq音乐" => {
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/qqmusic.3ae963eef7371b5a.png"
        }
        "kugou" | "酷狗音乐" => {
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/kugou.57f67a0e3a3ca1c9.png"
        }
        "kwmusic" | "kuwo" | "酷我音乐" => {
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/kwmusic.89b40e8d38a3d6c6.png"
        }
        "sodamusic" | "汽水音乐" => {
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/sodamusic.87a4a597630d64a7.png"
        }
        "spotify" => {
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/spotify.2a20df1b3e91ef78.png"
        }
        "itunes" | "applemusic" | "apple music" => {
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/apple.779cb95847d3747b.png"
        }
        "xiamipc" | "虾米音乐" => {
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/xiamipc.012ed67777438030.png"
        }
        _ => "",
    };
    url.to_owned()
}
