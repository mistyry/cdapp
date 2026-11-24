use std::ffi::{CStr, CString, c_char};

use cdapp_rtc_bridge::NAME_LEN;

pub(super) const OK: i32 = 0;
pub(super) const ERR_NOT_STARTED: i32 = -1;
const ERR_THREAD: i32 = -2;
pub(super) const ERR_LOAD: i32 = -3;
const ERR_ENGINE: i32 = -4;
const ERR_SOURCE: i32 = -5;
const ERR_STATE: i32 = -6;
pub(super) const ERR_JOIN: i32 = -10;
const ERR_ENCODER: i32 = -11;
const ERR_CAPTURE: i32 = -12;
const ERR_PUBLISH: i32 = -13;
const ERR_TOKEN: i32 = -14;
const ERR_AUDIO: i32 = -15;
pub(super) const ERR_SUBSCRIBE: i32 = -16;
const ERR_VOLUME: i32 = -17;
const ERR_DATA_STREAM: i32 = -18;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum BridgeError {
    #[error("屏幕共享线程未启动")]
    NotStarted,
    #[error("屏幕共享线程启动失败")]
    Thread,
    #[error("屏幕共享组件加载失败：系统错误 {0}")]
    Load(u32),
    #[error("屏幕共享引擎创建失败")]
    Engine,
    #[error("共享源不可用")]
    Source,
    #[error("屏幕共享状态不符")]
    State,
    #[error("进入分享房间失败：{0}")]
    Join(i32),
    #[error("编码设置失败：{0}")]
    Encoder(i32),
    #[error("屏幕采集失败：{0}")]
    Capture(i32),
    #[error("发布屏幕流失败：{0}")]
    Publish(i32),
    #[error("更换令牌失败：{0}")]
    Token(i32),
    #[error("推送屏幕声音失败：{0}")]
    Audio(i32),
    #[error("订阅屏幕流失败：{0}")]
    Subscribe(i32),
    #[error("调整屏幕共享音量失败：{0}")]
    Volume(i32),
    #[error("发送信令数据流失败：{0}")]
    DataStream(i32),
    #[error("参数包含空字符")]
    Nul,
    #[error("屏幕共享组件返回未知错误 {0}")]
    Unknown(i32),
}

pub(super) fn check(rc: i32, extra: i32) -> Result<(), BridgeError> {
    match rc {
        OK => Ok(()),
        ERR_NOT_STARTED => Err(BridgeError::NotStarted),
        ERR_THREAD => Err(BridgeError::Thread),
        ERR_LOAD => Err(BridgeError::Load(extra.cast_unsigned())),
        ERR_ENGINE => Err(BridgeError::Engine),
        ERR_SOURCE => Err(BridgeError::Source),
        ERR_STATE => Err(BridgeError::State),
        ERR_JOIN => Err(BridgeError::Join(extra)),
        ERR_ENCODER => Err(BridgeError::Encoder(extra)),
        ERR_CAPTURE => Err(BridgeError::Capture(extra)),
        ERR_PUBLISH => Err(BridgeError::Publish(extra)),
        ERR_TOKEN => Err(BridgeError::Token(extra)),
        ERR_AUDIO => Err(BridgeError::Audio(extra)),
        ERR_SUBSCRIBE => Err(BridgeError::Subscribe(extra)),
        ERR_VOLUME => Err(BridgeError::Volume(extra)),
        ERR_DATA_STREAM => Err(BridgeError::DataStream(extra)),
        other => Err(BridgeError::Unknown(other)),
    }
}

pub(super) fn cstr(s: &str) -> Result<CString, BridgeError> {
    CString::new(s).map_err(|_| BridgeError::Nul)
}

pub(super) fn int(v: u32) -> i32 {
    i32::try_from(v).unwrap_or(i32::MAX)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Window,
    Screen,
}

impl SourceKind {
    pub(super) fn raw(self) -> i32 {
        match self {
            Self::Window => 1,
            Self::Screen => 2,
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub kind: SourceKind,
    #[serde(serialize_with = "id_str")]
    pub id: u64,
    pub pid: u32,
    pub primary: bool,
    pub width: u32,
    pub height: u32,
    pub name: String,
    pub application: String,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn id_str<S: serde::Serializer>(id: &u64, s: S) -> Result<S::Ok, S::Error> {
    s.collect_str(id)
}

#[allow(clippy::missing_errors_doc)]
pub fn parse_id(s: &str) -> Result<u64, BridgeError> {
    s.parse().map_err(|_| BridgeError::Source)
}

pub(super) fn text(buf: &[c_char; NAME_LEN]) -> String {
    unsafe { CStr::from_ptr(buf.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}
