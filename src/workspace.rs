use crate::terminal;
use anyhow::{Context, Result, ensure};
use cef::*;
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    ptr::null_mut,
    sync::atomic::Ordering,
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::{COLOR_BTNFACE, CreateSolidBrush, DeleteObject, HBRUSH},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::*,
            Shell::{DefSubclassProc, ExtractIconW, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    w,
};

const NEW: usize = 101;
const CLOSE_TAB: usize = 102;
const BACK: usize = 108;
const FORWARD: usize = 109;
const RELOAD: usize = 104;
const NAVIGATE: usize = 105;
const CANCEL_EDIT: usize = 106;
unsafe extern "system" fn address_proc(
    hwnd: HWND,
    msg: u32,
    key: WPARAM,
    data: LPARAM,
    _id: usize,
    _reference: usize,
) -> LRESULT {
    if matches!(key, 13 | 27) {
        if msg == WM_KEYDOWN {
            COMMAND.set(if key == 13 { NAVIGATE } else { CANCEL_EDIT });
            return 0;
        }
        if msg == WM_CHAR {
            return 0;
        }
    }
    unsafe { DefSubclassProc(hwnd, msg, key, data) }
}
fn entered_url(address: HWND) -> Option<String> {
    let mut buf = vec![0; unsafe { GetWindowTextLengthW(address) } as usize + 1];
    let n = unsafe { GetWindowTextW(address, buf.as_mut_ptr(), buf.len() as i32) };
    let input = String::from_utf16_lossy(&buf[..n as usize]);
    let input = input.trim();
    if input == "about:blank"
        || std::path::Path::new(input.trim_matches('"')).is_absolute()
        || input.to_ascii_lowercase().starts_with("file:")
    {
        return crate::agent::navigation_url(input).ok();
    }
    if input.is_empty() {
        return None;
    }
    let url = if input.contains("://") {
        url::Url::parse(input)
    } else {
        url::Url::parse(&format!("https://{input}"))
    }
    .ok()?;
    (matches!(url.scheme(), "http" | "https") && url.host().is_some()).then(|| url.to_string())
}
thread_local! { static COMMAND:Cell<usize>=const { Cell::new(0) }; static CLICKED:Cell<HWND>=const {Cell::new(null_mut())}; }
unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_CTLCOLORSTATIC && unsafe { GetDlgCtrlID(l as HWND) } == 107 {
        return ACTIVE_BRUSH.with(|b| b.0 as LRESULT);
    }
    if msg == WM_CLOSE {
        COMMAND.set(103);
        return 0;
    }
    if msg == WM_COMMAND && [NEW, CLOSE_TAB, RELOAD, BACK, FORWARD].contains(&(w & 0xffff)) {
        CLICKED.set(l as HWND);
        COMMAND.set(w & 0xffff);
        return 0;
    }
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}
struct AccentBrush(HBRUSH);
impl Drop for AccentBrush {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.0);
        }
    }
}
thread_local! {static ACTIVE_BRUSH:AccentBrush=AccentBrush(unsafe{CreateSolidBrush(0xc86200)});}
struct Host(HWND);
impl Drop for Host {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0);
        }
    }
}
impl Host {
    fn new(size: (i32, i32, bool)) -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let name = w!("AibroWorkspace");
            let path: Vec<_> =
                std::os::windows::ffi::OsStrExt::encode_wide(std::env::current_exe()?.as_os_str())
                    .chain(Some(0))
                    .collect();
            let class = WNDCLASSW {
                hInstance: instance,
                hIcon: ExtractIconW(instance, path.as_ptr(), 0),
                lpszClassName: name,
                lpfnWndProc: Some(window_proc),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: (COLOR_BTNFACE + 1) as HBRUSH,
                ..Default::default()
            };
            ensure!(
                RegisterClassW(&class) != 0,
                "Could not register workspace window"
            );
            let hwnd = CreateWindowExW(
                0,
                name,
                w!("Aibro"),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_CLIPCHILDREN,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                size.0,
                size.1,
                null_mut(),
                null_mut(),
                instance,
                std::ptr::null(),
            );
            ensure!(!hwnd.is_null(), "Could not create workspace window");
            ShowWindow(hwnd, if size.2 { SW_SHOWMAXIMIZED } else { SW_SHOW });
            Ok(Self(hwnd))
        }
    }
}
thread_local! {
    static WORKSPACE:RefCell<Option<Workspace>>=const { RefCell::new(None) };
}
struct Workspace {
    size_file: PathBuf,
    saved_size: (i32, i32, bool),
    host: Host,
    strip: HWND,
    indicator: HWND,
    indicator_rect: (i32, i32),
    address: HWND,
    reload: HWND,
    back: HWND,
    forward: HWND,
    _toolbar_icons: [ButtonIcon; 3],
    shown_url: String,
    add: HWND,
    plus_x: i32,
    right: Browser,
    service: terminal::Panel,
    pending: std::collections::BTreeMap<(i32, i32), Host>,
    home: String,
    tabs: Vec<Tab>,
    active: Option<i32>,
    last: (i32, i32, i32, i32),
    closing: bool,
}
struct Tab {
    container: Host,
    left: Browser,
    title: String,
    close: Host,
    close_pos: Option<(i32, i32)>,
}
wrap_keyboard_handler! {
    struct PanelKeyboard;
    impl KeyboardHandler {
        fn on_pre_key_event(&self, browser: Option<&mut Browser>, event: Option<&KeyEvent>,
            _os_event: Option<&mut cef::sys::MSG>, _shortcut: Option<&mut i32>) -> i32 {
            let Some(event) = event else { return 0 };
            // CEF event flags: Shift, Control, Alt and Command.
            let modifiers = event.modifiers & (2 | 4 | 8 | 128);
            if event.type_ == KeyEventType::RAWKEYDOWN && event.windows_key_code == 0x56
                && modifiers == 4 && let Some(frame) = browser.and_then(|b| b.focused_frame()) {
                frame.paste();
                return 1;
            }
            0
        }
    }
}
wrap_client! { struct PanelClient; impl Client {
    fn keyboard_handler(&self) -> Option<KeyboardHandler> { Some(PanelKeyboard::new()) }
} }
fn control(parent: HWND, class: *const u16, label: *const u16, id: usize) -> Result<HWND> {
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class,
            label,
            WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
            0,
            0,
            1,
            1,
            parent,
            id as _,
            GetModuleHandleW(std::ptr::null()),
            std::ptr::null(),
        )
    };
    ensure!(!hwnd.is_null(), "Could not create workspace control");
    Ok(hwnd)
}
struct ButtonIcon(HICON);
impl Drop for ButtonIcon {
    fn drop(&mut self) {
        unsafe {
            DestroyIcon(self.0);
        }
    }
}
fn toolbar_button(
    parent: HWND,
    id: usize,
    label: *const u16,
    data: &[u8],
) -> Result<(HWND, ButtonIcon)> {
    let button = control(parent, w!("BUTTON"), label, id)?;
    unsafe {
        let icon =
            CreateIconFromResourceEx(data.as_ptr(), data.len() as u32, 1, 0x30000, 20, 20, 0);
        ensure!(!icon.is_null(), "Cannot load toolbar icon");
        let icon = ButtonIcon(icon);
        SetWindowLongW(
            button,
            GWL_STYLE,
            GetWindowLongW(button, GWL_STYLE) | BS_ICON,
        );
        SendMessageW(button, BM_SETIMAGE, IMAGE_ICON as usize, icon.0 as isize);
        let tip = CreateWindowExW(
            WS_EX_TOPMOST,
            TOOLTIPS_CLASSW,
            std::ptr::null(),
            WS_POPUP | TTS_ALWAYSTIP,
            0,
            0,
            0,
            0,
            parent,
            null_mut(),
            GetModuleHandleW(std::ptr::null()),
            std::ptr::null(),
        );
        ensure!(!tip.is_null(), "Cannot create toolbar tooltip");
        let tool = TTTOOLINFOW {
            cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_IDISHWND | TTF_SUBCLASS,
            hwnd: parent,
            uId: button as usize,
            lpszText: label.cast_mut(),
            ..Default::default()
        };
        ensure!(
            SendMessageW(tip, TTM_ADDTOOLW, 0, &tool as *const _ as isize) != 0,
            "Cannot attach toolbar tooltip"
        );
        Ok((button, icon))
    }
}
pub fn start(url: &str, root: PathBuf, client: Client) -> Result<()> {
    let size_file = root.join("window-size.json");
    let saved_size = std::fs::read(&size_file)
        .ok()
        .and_then(|data| serde_json::from_slice::<(i32, i32, bool)>(&data).ok())
        .filter(|(w, h, _)| *w > 0 && *h > 0)
        .unwrap_or((1280, 840, false));
    let host = Host::new(saved_size)?;
    unsafe {
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as _,
            dwICC: ICC_TAB_CLASSES,
        });
    }
    let strip = control(host.0, WC_TABCONTROLW, w!("탭"), 0)?;
    let indicator = control(host.0, w!("STATIC"), w!(""), 107)?;
    let address = control(host.0, w!("EDIT"), w!(""), 0)?;
    unsafe {
        let style = GetWindowLongW(address, GWL_STYLE);
        SetWindowLongW(
            address,
            GWL_STYLE,
            style | ES_AUTOHSCROLL | WS_TABSTOP as i32,
        );
        ensure!(
            SetWindowSubclass(address, Some(address_proc), 1, 0) != 0,
            "Cannot initialize address input"
        );
    }
    let (back, back_icon) = toolbar_button(
        host.0,
        BACK,
        w!("뒤로가기"),
        include_bytes!("../assets/back.png"),
    )?;
    let (forward, forward_icon) = toolbar_button(
        host.0,
        FORWARD,
        w!("앞으로가기"),
        include_bytes!("../assets/forward.png"),
    )?;
    let (reload, reload_icon) = toolbar_button(
        host.0,
        RELOAD,
        w!("새로고침"),
        include_bytes!("../assets/reload.png"),
    )?;
    let add = control(host.0, w!("BUTTON"), w!("+"), NEW)?;

    let service = terminal::serve(root)?;
    let (container, left) = create_page(host.0, url, client)?;
    let mut context =
        request_context_create_context(Some(&RequestContextSettings::default()), None)
            .context("Cannot create terminal context")?;
    let right = browser_host_create_browser_sync(
        Some(
            &WindowInfo {
                runtime_style: RuntimeStyle::ALLOY,
                ..Default::default()
            }
            .set_as_child(
                sys::HWND(host.0.cast()),
                &Rect {
                    x: 900,
                    y: 0,
                    width: 300,
                    height: 800,
                },
            ),
        ),
        Some(&mut PanelClient::new()),
        Some(&CefString::from(service.url.as_str())),
        Some(&BrowserSettings::default()),
        None,
        Some(&mut context),
    )
    .context("Cannot create terminal pane")?;
    WORKSPACE.with(|s| {
        *s.borrow_mut() = Some(Workspace {
            size_file,
            saved_size,
            host,
            strip,
            indicator,
            indicator_rect: (0, 0),
            address,
            reload,
            back,
            forward,
            _toolbar_icons: [back_icon, forward_icon, reload_icon],
            shown_url: String::new(),
            add,
            plus_x: -1,
            right,
            service,
            pending: Default::default(),
            home: url.to_owned(),
            tabs: Vec::new(),
            active: None,
            last: (0, 0, 0, 0),
            closing: false,
        })
    });
    attach(container, left);
    Ok(())
}
fn label(strip: HWND, index: usize, title: &str, message: u32) {
    let mut text = format!("{title}      ")
        .encode_utf16()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let item = TCITEMW {
        mask: TCIF_TEXT,
        pszText: text.as_mut_ptr(),
        ..Default::default()
    };
    unsafe {
        SendMessageW(strip, message, index, &item as *const _ as isize);
    }
}
pub fn open(url: &str, client: Client) -> Result<i32> {
    let parent = WORKSPACE
        .with(|s| s.borrow().as_ref().filter(|w| !w.closing).map(|w| w.host.0))
        .context("Workspace is closing")?;
    let (container, left) = create_page(parent, url, client)?;
    Ok(attach(container, left))
}
fn create_page(parent: HWND, url: &str, mut client: Client) -> Result<(Host, Browser)> {
    let container = Host(control(parent, w!("STATIC"), w!(""), 0)?);
    let child = |style, bounds: &Rect| {
        WindowInfo {
            runtime_style: style,
            ..Default::default()
        }
        .set_as_child(sys::HWND(container.0.cast()), bounds)
    };
    let settings = BrowserSettings::default();
    let left = browser_host_create_browser_sync(
        Some(&child(
            RuntimeStyle::CHROME,
            &Rect {
                x: 0,
                y: 0,
                width: 900,
                height: 800,
            },
        )),
        Some(&mut client),
        Some(&CefString::from(url)),
        Some(&settings),
        None,
        None,
    )
    .context("Cannot create browsing pane")?;
    Ok((container, left))
}
fn attach(container: Host, left: Browser) -> i32 {
    let id = left.identifier();
    WORKSPACE.with(|s| {
        let mut slot = s.borrow_mut();
        let w = slot.as_mut().unwrap();
        let index = w.tabs.len();
        let title = format!("탭 {id}");
        label(w.strip, index, &title, TCM_INSERTITEMW);
        let close = Host(
            control(w.host.0, w!("BUTTON"), w!("×"), CLOSE_TAB).expect("create tab close button"),
        );
        w.tabs.push(Tab {
            close,
            close_pos: None,
            container,
            left,
            title,
        });
        unsafe {
            SendMessageW(w.strip, TCM_SETCURSEL, index, 0);
        }
    });
    id
}
pub fn prepare_popup(opener: i32, popup: i32, info: &mut WindowInfo) -> Result<()> {
    WORKSPACE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let w = slot
            .as_mut()
            .filter(|w| !w.closing)
            .context("Workspace closing")?;
        let container = Host(control(w.host.0, w!("STATIC"), w!(""), 0)?);
        *info = info.clone().set_as_child(
            sys::HWND(container.0.cast()),
            &Rect {
                x: 0,
                y: 0,
                width: 900,
                height: 800,
            },
        );
        w.pending.insert((opener, popup), container);
        Ok(())
    })
}
pub fn finish_popup(key: (i32, i32), browser: Option<&Browser>) {
    let container =
        WORKSPACE.with(|s| s.borrow_mut().as_mut().and_then(|w| w.pending.remove(&key)));
    if let (Some(c), Some(b)) = (container, browser) {
        attach(c, b.clone());
    }
}
pub fn activate(id: i32) -> Result<()> {
    WORKSPACE.with(|s| {
        let s = s.borrow();
        let w = s.as_ref().context("Workspace closed")?;
        let index = w
            .tabs
            .iter()
            .position(|t| t.left.identifier() == id)
            .context("Unknown tab")?;
        unsafe {
            SendMessageW(w.strip, TCM_SETCURSEL, index, 0);
        }
        Ok(())
    })
}
pub fn selected() -> Option<i32> {
    WORKSPACE.with(|s| {
        let s = s.borrow();
        let w = s.as_ref()?;
        let index = unsafe { SendMessageW(w.strip, TCM_GETCURSEL, 0, 0) };
        w.tabs.get(index as usize).map(|t| t.left.identifier())
    })
}
pub fn tick(is_open: impl Fn(i32) -> bool) {
    let command = COMMAND.replace(0);
    let clicked = CLICKED.replace(null_mut());
    if command == NEW {
        let home = WORKSPACE.with(|s| s.borrow().as_ref().map(|w| w.home.clone()));
        if let Some(url) = home {
            let _ = crate::runtime::open(&url);
        }
    }
    if command == CLOSE_TAB {
        let target = WORKSPACE.with(|s| {
            s.borrow().as_ref().and_then(|w| {
                w.tabs
                    .iter()
                    .find(|t| t.close.0 == clicked)
                    .map(|t| t.left.identifier())
            })
        });
        if let Some(id) = target {
            let _ = crate::runtime::close_tab(id);
        }
    }
    WORKSPACE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(w) = slot.as_mut() else { return };
        let mut selected = unsafe { SendMessageW(w.strip, TCM_GETCURSEL, 0, 0) }.max(0) as usize;
        if command == 103 {
            w.closing = true;
        }
        for t in &w.tabs {
            if command == 103 && is_open(t.left.identifier()) {
                if let Some(h) = t.left.host() {
                    h.close_browser(1);
                }
            }
        }
        for index in (0..w.tabs.len()).rev() {
            if !is_open(w.tabs[index].left.identifier()) {
                w.tabs.remove(index);
                unsafe {
                    SendMessageW(w.strip, TCM_DELETEITEM, index, 0);
                }
                if index < selected {
                    selected -= 1;
                }
                selected = selected.min(w.tabs.len().saturating_sub(1));
                unsafe {
                    SendMessageW(w.strip, TCM_SETCURSEL, selected, 0);
                }
            }
        }
        if w.tabs.is_empty() {
            *slot = None;
            return;
        }
        let tab = &w.tabs[selected];
        let id = tab.left.identifier();
        let mut rect = RECT::default();
        unsafe {
            GetClientRect(w.host.0, &mut rect);
        }
        let width = rect.right;
        let height = (rect.bottom - 62).max(1);
        let split = width * (100 - w.service.width.load(Ordering::Relaxed) as i32) / 100;
        let switched = w.active != Some(id);
        let dims = (id, width, height, split);
        if w.last != dims {
            let mut placement = WINDOWPLACEMENT {
                length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            if unsafe {
                IsIconic(w.host.0) == 0 && GetWindowPlacement(w.host.0, &mut placement) != 0
            } {
                let r = placement.rcNormalPosition;
                let size = (
                    r.right - r.left,
                    r.bottom - r.top,
                    placement.showCmd == SW_SHOWMAXIMIZED as u32,
                );
                if size != w.saved_size {
                    let tmp = w.size_file.with_extension("tmp");
                    if std::fs::write(&tmp, serde_json::to_vec(&size).unwrap_or_default())
                        .and_then(|_| std::fs::rename(&tmp, &w.size_file))
                        .is_ok()
                    {
                        w.saved_size = size;
                    }
                }
            }
            unsafe {
                MoveWindow(w.back, 2, 35, 32, 25, 1);
                MoveWindow(w.forward, 36, 35, 32, 25, 1);
                MoveWindow(w.reload, 70, 35, 32, 25, 1);
                MoveWindow(w.address, 106, 35, (width - 110).max(1), 25, 1);
                MoveWindow(w.strip, 0, 0, (width - 34).max(1), 34, 1);
                if w.active != Some(id) {
                    for t in &w.tabs {
                        ShowWindow(
                            t.container.0,
                            if t.left.identifier() == id {
                                SW_SHOW
                            } else {
                                SW_HIDE
                            },
                        );
                    }
                    w.active = Some(id);
                }
                MoveWindow(tab.container.0, 0, 62, split, height, 1);
                for (b, x, y, size) in [
                    (&tab.left, 0, 0, split),
                    (&w.right, split, 62, width - split),
                ] {
                    if let Some(h) = b.host() {
                        MoveWindow(h.window_handle().0.cast(), x, y, size, height, 1);
                    }
                }
            }
            w.last = dims;
        }
        layout_tab_buttons(w, width);
        let tab = &mut w.tabs[selected];
        unsafe {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled};
            for (button, available) in [
                (w.back, tab.left.can_go_back()),
                (w.forward, tab.left.can_go_forward()),
            ] {
                if (IsWindowEnabled(button) != 0) != (available != 0) {
                    EnableWindow(button, available);
                }
            }
        }
        match command {
            BACK if tab.left.can_go_back() != 0 => tab.left.go_back(),
            FORWARD if tab.left.can_go_forward() != 0 => tab.left.go_forward(),
            RELOAD => tab.left.reload(),
            NAVIGATE => {
                if let (Some(url), Some(frame)) = (entered_url(w.address), tab.left.main_frame()) {
                    frame.load_url(Some(&CefString::from(url.as_str())));
                    if let Some(host) = tab.left.host() {
                        host.set_focus(1);
                    }
                } else {
                    unsafe {
                        SendMessageW(w.address, EM_SETSEL, 0, -1);
                    }
                }
            }
            _ => {}
        }
        let url = tab
            .left
            .main_frame()
            .map(|frame| CefString::from(&frame.url()).to_string())
            .unwrap_or_default();
        if switched || matches!(command, CANCEL_EDIT | RELOAD) || url != w.shown_url {
            let text: Vec<_> = url.encode_utf16().chain(Some(0)).collect();
            unsafe {
                SetWindowTextW(w.address, text.as_ptr());
            }
            w.shown_url = url;
        }
        if let Some(entry) = tab.left.host().and_then(|h| h.visible_navigation_entry()) {
            let title = CefString::from(&entry.title()).to_string();
            let title: String = title.chars().take(24).collect();
            if !title.is_empty() && title != tab.title {
                label(w.strip, selected, &title, TCM_SETITEMW);
                tab.title = title;
            }
        }
    });
}
fn layout_tab_buttons(w: &mut Workspace, width: i32) {
    let mut last_right = 0;
    let strip_width = (width - 34).max(1);
    unsafe {
        let arrow = FindWindowExW(w.strip, null_mut(), UPDOWN_CLASSW, std::ptr::null());
        let mut limit = strip_width;
        if !arrow.is_null() && IsWindowVisible(arrow) != 0 {
            let mut r = RECT::default();
            GetWindowRect(arrow, &mut r);
            limit -= r.right - r.left;
        }
        for (index, t) in w.tabs.iter_mut().enumerate() {
            let mut r = RECT::default();
            if SendMessageW(w.strip, TCM_GETITEMRECT, index, &mut r as *mut _ as isize) == 0 {
                continue;
            }
            if w.active == Some(t.left.identifier()) {
                let x = r.left.max(0);
                let size = (r.right.min(limit) - x).max(0);
                if w.indicator_rect != (x, size) {
                    SetWindowPos(
                        w.indicator,
                        HWND_TOP,
                        x,
                        28,
                        size,
                        4,
                        SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                    w.indicator_rect = (x, size);
                }
            }
            last_right = r.right;
            let x = r.right - 24;
            let y = (r.top + r.bottom - 18) / 2;
            let pos = (x >= 0 && r.right <= limit).then_some((x, y));
            if t.close_pos != pos || (pos.is_none() && IsWindowVisible(t.close.0) != 0) {
                if let Some((x, y)) = pos {
                    SetWindowPos(
                        t.close.0,
                        HWND_TOP,
                        x,
                        y,
                        19,
                        18,
                        SWP_SHOWWINDOW | SWP_NOACTIVATE,
                    );
                } else {
                    ShowWindow(t.close.0, SW_HIDE);
                }
                t.close_pos = pos;
            }
        }
        let x = (last_right + 3).clamp(0, strip_width);
        if w.plus_x != x {
            SetWindowPos(
                w.add,
                HWND_TOP,
                x,
                1,
                30,
                26,
                SWP_SHOWWINDOW | SWP_NOACTIVATE,
            );
            w.plus_x = x;
        }
    }
}
pub fn active() -> bool {
    WORKSPACE.with(|s| s.borrow().is_some())
}
