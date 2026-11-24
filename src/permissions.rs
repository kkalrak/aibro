use cef::*;
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    time::{Duration, Instant},
};

enum Reply {
    Prompt(u64, PermissionPromptCallback),
    Media(MediaAccessCallback),
}
struct Pending {
    origin: String,
    mask: u32,
    reply: Reply,
    expires: Instant,
}
#[derive(Default)]
struct State {
    armed: BTreeMap<i32, (String, Instant)>,
    pending: BTreeMap<(i32, String), Pending>,
}
thread_local! {static STATE:RefCell<State>=RefCell::new(State::default());}
fn origin(b: &Browser) -> Option<String> {
    let url = url::Url::parse(&CefString::from(&b.main_frame()?.url()).to_string()).ok()?;
    Some(url.origin().ascii_serialization())
}
fn armed(b: &Browser) -> bool {
    let current = origin(b);
    STATE.with(|s| {
        s.borrow()
            .armed
            .get(&b.identifier())
            .is_some_and(|(o, t)| Some(o) == current.as_ref() && Instant::now() < *t)
    })
}
pub fn watch(b: &Browser) -> Value {
    let tab = b.identifier();
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if let Some(o) = origin(b) {
            s.armed
                .insert(tab, (o, Instant::now() + Duration::from_secs(60)));
        }
        json!(
            s.pending
                .iter()
                .filter(|((id, _), _)| *id == tab)
                .map(|((_, key), p)| {
                    let names: &[&str] = match &p.reply {
                        Reply::Media(_) => &[
                            "audio_capture",
                            "video_capture",
                            "desktop_audio",
                            "desktop_video",
                        ],
                        Reply::Prompt(..) => &[
                            "ar",
                            "camera_pan_tilt_zoom",
                            "camera",
                            "captured_surface_control",
                            "clipboard",
                            "top_level_storage_access",
                            "disk_quota",
                            "local_fonts",
                            "geolocation",
                            "hand_tracking",
                            "identity_provider",
                            "idle_detection",
                            "microphone",
                            "midi_sysex",
                            "multiple_downloads",
                            "notifications",
                            "keyboard_lock",
                            "pointer_lock",
                            "protected_media_identifier",
                            "protocol_handler",
                            "storage_access",
                            "vr",
                            "web_app_installation",
                            "window_management",
                            "file_system_access",
                            "local_network_access",
                        ],
                    };
                    let permissions = (0..32)
                        .filter(|bit| p.mask & (1u32 << bit) != 0)
                        .map(|bit| {
                            names
                                .get(bit)
                                .map(|n| n.to_string())
                                .unwrap_or_else(|| format!("permission_bit_{bit}"))
                        })
                        .collect::<Vec<_>>();
                    json!({"request":key,"origin":p.origin,"permissions":permissions})
                })
                .collect::<Vec<_>>()
        )
    })
}
fn complete(p: Pending, allow: bool) {
    match p.reply {
        Reply::Prompt(_, cb) => cb.cont(if allow {
            PermissionRequestResult::ACCEPT
        } else {
            PermissionRequestResult::DENY
        }),
        Reply::Media(cb) => cb.cont(if allow { p.mask } else { 0 }),
    }
}
pub fn decide(tab: i32, key: &str, allow: bool) -> Result<Value, String> {
    let p = STATE
        .with(|s| s.borrow_mut().pending.remove(&(tab, key.into())))
        .ok_or("Permission request expired")?;
    complete(p, allow);
    Ok(json!({"allowed":allow}))
}
pub fn tick() {
    let expired = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let now = Instant::now();
        s.armed.retain(|_, (_, t)| *t > now);
        s.pending
            .extract_if(.., |_, p| p.expires <= now)
            .map(|(_, p)| p)
            .collect::<Vec<_>>()
    });
    for p in expired {
        complete(p, false);
    }
}
pub fn clear(tab: i32) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.armed.remove(&tab);
        s.pending.retain(|(id, _), _| *id != tab);
    });
}
fn save(b: &Browser, o: &CefString, mask: u32, reply: Reply) -> i32 {
    STATE.with(|s| {
        s.borrow_mut().pending.insert(
            (b.identifier(), uuid::Uuid::new_v4().to_string()),
            Pending {
                origin: o.to_string(),
                mask,
                reply,
                expires: Instant::now() + Duration::from_secs(60),
            },
        )
    });
    1
}
wrap_permission_handler! {
 struct Handler;
 impl PermissionHandler{
    fn on_show_permission_prompt(&self,b:Option<&mut Browser>,id:u64,o:Option<&CefString>,mask:u32,cb:Option<&mut PermissionPromptCallback>)->i32{
        let (Some(b),Some(o),Some(cb))=(b,o,cb) else{return 0};if !armed(b){return 0}
        save(b,o,mask,Reply::Prompt(id,cb.clone()))
    }
    fn on_request_media_access_permission(&self,b:Option<&mut Browser>,_f:Option<&mut Frame>,o:Option<&CefString>,mask:u32,cb:Option<&mut MediaAccessCallback>)->i32{
        let (Some(b),Some(o),Some(cb))=(b,o,cb) else{return 0};if !armed(b){return 0}
        save(b,o,mask,Reply::Media(cb.clone()))
    }
    fn on_dismiss_permission_prompt(&self,b:Option<&mut Browser>,id:u64,_r:PermissionRequestResult){
        if let Some(b)=b{STATE.with(|s|s.borrow_mut().pending.retain(|(tab,_),p|*tab!=b.identifier() || !matches!(p.reply,Reply::Prompt(n,_) if n==id)));}
    }
 }
}
pub fn handler() -> PermissionHandler {
    Handler::new()
}
