use cef::*;
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    sync::mpsc,
    time::{Duration, Instant},
};
pub type Reply = mpsc::Sender<Result<Value, String>>;
pub struct Work {
    pub op: UiOp,
    pub reply: Reply,
    pub deadline: Instant,
}
pub enum UiOp {
    List,
    Open(String),
    Close(i32),
    Activate(i32),
    Permissions(i32),
    Decide(i32, String, bool),
    Cdp(i32, String, Value),
    Shutdown,
}
struct Pending {
    reply: Reply,
    deadline: Instant,
}
#[derive(Default)]
struct State {
    browsers: BTreeMap<i32, Browser>,
    registrations: BTreeMap<i32, Registration>,
    pending: BTreeMap<i32, Pending>,
    sequence: i32,
    quit: bool,
}
thread_local! { static STATE: RefCell<State> = RefCell::new(State::default()); }
wrap_dev_tools_message_observer! {
    struct Observer;
    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(&self, _browser: Option<&mut Browser>, message_id: i32, success: i32, result: Option<&[u8]>) {
            let pending = STATE.with(|s| s.borrow_mut().pending.remove(&message_id));
            if let Some(p) = pending {
                let value = serde_json::from_slice(result.unwrap_or(b"{}"));
                let answer = if success != 0 { value.map_err(|e| e.to_string()) }
                    else { Err(format!("CDP: {}",String::from_utf8_lossy(result.unwrap_or(b"unknown error")))) };
                let _ = p.reply.send(answer);
            }
        }
    }
}
wrap_life_span_handler! {
    struct Life { popup:Option<(i32,i32)> }
    impl LifeSpanHandler {
        fn on_before_popup(&self,browser:Option<&mut Browser>,_frame:Option<&mut Frame>,popup_id:i32,_url:Option<&CefString>,_name:Option<&CefString>,_disposition:WindowOpenDisposition,_gesture:i32,_features:Option<&PopupFeatures>,window:Option<&mut WindowInfo>,client:Option<&mut Option<Client>>,_settings:Option<&mut BrowserSettings>,_extra:Option<&mut Option<DictionaryValue>>,_access:Option<&mut i32>)->i32 {
            let (Some(b),Some(info),Some(client))=(browser,window,client) else{return 1};
            let key=(b.identifier(),popup_id);
            if crate::workspace::prepare_popup(key.0,key.1,info).is_err(){return 1}
            *client=Some(AgentClient::new(Some(key)));0
        }
        fn on_before_popup_aborted(&self,browser:Option<&mut Browser>,popup_id:i32){
            if let Some(b)=browser{crate::workspace::finish_popup((b.identifier(),popup_id),None);}
        }
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            if let Some(b) = browser {
                if let Some(key)=self.popup{crate::workspace::finish_popup(key,Some(b));}
                let mut observer = Observer::new();
                let registration = b.host().and_then(|h| h.add_dev_tools_message_observer(Some(&mut observer)));
                STATE.with(|s| { let mut s=s.borrow_mut(); s.browsers.insert(b.identifier(),b.clone());
                    if let Some(r)=registration { s.registrations.insert(b.identifier(),r); } });
            }
        }
        fn on_before_close(&self, browser: Option<&mut Browser>) {
            if let Some(b)=browser { crate::permissions::clear(b.identifier()); STATE.with(|s| { let mut s=s.borrow_mut();
                s.browsers.remove(&b.identifier()); s.registrations.remove(&b.identifier());
                if s.browsers.is_empty() { s.quit=true; } }); }
        }
    }
}
wrap_client! {
    struct AgentClient {popup:Option<(i32,i32)>}
    impl Client { fn permission_handler(&self)->Option<PermissionHandler>{Some(crate::permissions::handler())} fn life_span_handler(&self) -> Option<LifeSpanHandler> { Some(Life::new(self.popup)) } }
}
pub(crate) fn open(url: &str) -> Result<Value, String> {
    let id = crate::workspace::open(url, AgentClient::new(None)).map_err(|e| e.to_string())?;
    Ok(json!({"tab":id}))
}
wrap_browser_process_handler! {
    struct Process {root:std::path::PathBuf}
    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            let url=std::env::args().find_map(|a| a.strip_prefix("--url=").map(str::to_owned))
                .unwrap_or_else(|| "https://example.com".into());
            if let Err(e)=crate::workspace::start(&url,self.root.clone(),AgentClient::new(None)) { eprintln!("{e}"); STATE.with(|s| s.borrow_mut().quit=true); }
        }
        fn default_client(&self) -> Option<Client> { Some(AgentClient::new(None)) }
    }
}
wrap_app! {
    struct AgentApp {root:std::path::PathBuf}
    impl App { fn browser_process_handler(&self)->Option<BrowserProcessHandler> { Some(Process::new(self.root.clone())) } }
}
fn browser(id: i32) -> Result<Browser, String> {
    STATE
        .with(|s| s.borrow().browsers.get(&id).cloned())
        .ok_or_else(|| format!("Unknown tab {id}; call tabs"))
}
pub fn close_tab(id: i32) -> Result<Value, String> {
    let b = browser(id)?;
    if STATE.with(|s| s.borrow().browsers.len() == 1) {
        open("about:blank")?;
    }
    b.host().ok_or("No browser host")?.close_browser(1);
    Ok(json!({"closing":id}))
}
fn dispatch(work: Work) {
    if Instant::now() > work.deadline {
        let _ = work
            .reply
            .send(Err("Command expired before execution".into()));
        return;
    }
    let result=match work.op {
        UiOp::List=>Ok(STATE.with(|s| json!(s.borrow().browsers.iter().map(|(id,b)| json!({"tab":id,"active":crate::workspace::selected()==Some(*id),
            "url":b.main_frame().map(|f| CefString::from(&f.url()).to_string()),"loading":b.is_loading()!=0
        })).collect::<Vec<_>>()))),
        UiOp::Open(url)=>open(&url),
        UiOp::Shutdown=> {
            let browsers=STATE.with(|s| s.borrow().browsers.values().cloned().collect::<Vec<_>>());
            for b in browsers { if let Some(h)=b.host() { h.close_browser(1); } }
            Ok(json!({"closing":true}))
        }
        UiOp::Close(id)=>close_tab(id),
        UiOp::Activate(id)=>crate::workspace::activate(id).map(|_|json!({"tab":id,"active":true})).map_err(|e|e.to_string()),
        UiOp::Permissions(id)=>browser(id).map(|b|crate::permissions::watch(&b)),
        UiOp::Decide(id,key,allow)=>crate::permissions::decide(id,&key,allow),
        UiOp::Cdp(id,method,params)=>match browser(id).and_then(|b| b.host().ok_or_else(|| "No browser host".into())) {
            Err(e)=>Err(e),
            Ok(host)=> {
                let seq=STATE.with(|s| { let mut s=s.borrow_mut(); s.sequence+=1; let id=s.sequence;
                    s.pending.insert(id,Pending {reply:work.reply.clone(),deadline:work.deadline}); id });
                let message=json!({"id":seq,"method":method,"params":params}).to_string();
                if host.send_dev_tools_message(Some(message.as_bytes()))!=0 { return; }
                STATE.with(|s| s.borrow_mut().pending.remove(&seq));
                Err("CEF rejected DevTools command".into())
            }
        }
    };
    let _ = work.reply.send(result);
}
fn data_root() -> std::path::PathBuf {
    std::env::args()
        .find_map(|a| {
            a.strip_prefix("--aibro-data-dir=")
                .map(std::ffi::OsString::from)
        })
        .or_else(|| std::env::var_os("AIBRO_DATA_DIR"))
        .map(std::path::PathBuf::from)
        .unwrap_or(
            std::env::current_exe()
                .expect("executable path")
                .parent()
                .unwrap()
                .join(".aibro"),
        )
}
fn reserve_profile(
    base: std::path::PathBuf,
) -> anyhow::Result<(std::path::PathBuf, std::fs::File)> {
    let base = std::path::absolute(base)?;
    let mut root = base.clone();
    loop {
        std::fs::create_dir_all(&root)?;
        let lease = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("instance.lock"))?;
        match lease.try_lock() {
            Ok(()) => return Ok((root, lease)),
            Err(std::fs::TryLockError::WouldBlock) => {
                root = base
                    .join("instances")
                    .join(uuid::Uuid::new_v4().to_string())
            }
            Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
        }
    }
}
pub fn run(main_args: MainArgs, sandbox: *mut u8) -> anyhow::Result<()> {
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    let base = data_root();
    let mut subprocess_app = AgentApp::new(base.clone());
    if execute_process(Some(&main_args), Some(&mut subprocess_app), sandbox) >= 0 {
        return Ok(());
    }
    let (root, _profile_lease) = reserve_profile(base)?;
    let mut app = AgentApp::new(root.clone());
    let profile = root.join("profile");
    let settings = Settings {
        root_cache_path: CefString::from(profile.to_string_lossy().as_ref()),
        cache_path: CefString::from(profile.to_string_lossy().as_ref()),
        log_file: CefString::from(root.join("chromium.log").to_string_lossy().as_ref()),
        ..Default::default()
    };
    anyhow::ensure!(
        initialize(Some(&main_args), Some(&settings), Some(&mut app), sandbox) != 0,
        "CEF initialization failed"
    );
    let (tx, rx) = mpsc::channel();
    let service = crate::api::start(tx, &root)?;
    loop {
        do_message_loop_work();
        crate::permissions::tick();
        for work in rx.try_iter().take(32) {
            dispatch(work);
        }
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            let now = Instant::now();
            s.pending.retain(|_, p| {
                if p.deadline < now {
                    let _ = p.reply.send(Err("CDP timed out".into()));
                    false
                } else {
                    true
                }
            });
        });
        crate::workspace::tick(|id| STATE.with(|s| s.borrow().browsers.contains_key(&id)));
        if STATE.with(|s| s.borrow().quit) && !crate::workspace::active() {
            break;
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    service.stop();
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        for (_, p) in std::mem::take(&mut s.pending) {
            let _ = p.reply.send(Err("Browser closed".into()));
        }
        s.registrations.clear();
        s.browsers.clear();
    });
    shutdown();
    Ok(())
}
