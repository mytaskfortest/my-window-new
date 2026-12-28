use std::{
    collections::HashMap,
    iter::FromIterator,
    net::IpAddr,
    sync::{Arc, Mutex},
};

use cidr_utils::cidr::IpCidr;
use sciter::Value;

use hbb_common::{
    allow_err,
    config::{LocalConfig, PeerConfig},
    log,
};

#[cfg(not(feature = "flutter"))]
use crate::ui_session_interface::Session;
use crate::{common::get_app_name, ipc, ui_interface::*};

mod cm;
#[cfg(feature = "inline")]
pub mod inline;
pub mod remote;

#[allow(dead_code)]
type Status = (i32, bool, i64, String);

lazy_static::lazy_static! {
    // stupid workaround for https://sciter.com/forums/topic/crash-on-latest-tis-mac-sdk-sometimes/
    static ref STUPID_VALUES: Mutex<Vec<Arc<Vec<Value>>>> = Default::default();
}

#[cfg(not(feature = "flutter"))]
lazy_static::lazy_static! {
    pub static ref CUR_SESSION: Arc<Mutex<Option<Session<remote::SciterHandler>>>> = Default::default();
}

struct UIHostHandler;

pub fn start(args: &mut [String]) {
    #[cfg(target_os = "macos")]
    crate::platform::delegate::show_dock();
    #[cfg(all(target_os = "linux", feature = "inline"))]
    {
        let app_dir = std::env::var("APPDIR").unwrap_or("".to_string());
        let mut so_path = "/usr/share/rustdesk/libsciter-gtk.so".to_owned();
        for (prefix, dir) in [
            ("", "/usr"),
            ("", "/app"),
            (&app_dir, "/usr"),
            (&app_dir, "/app"),
        ]
        .iter()
        {
            let path = format!("{prefix}{dir}/share/rustdesk/libsciter-gtk.so");
            if std::path::Path::new(&path).exists() {
                so_path = path;
                break;
            }
        }
        sciter::set_library(&so_path).ok();
    }
    #[cfg(windows)]
    // Check if there is a sciter.dll nearby.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let sciter_dll_path = parent.join("sciter.dll");
            if sciter_dll_path.exists() {
                // Try to set the sciter dll.
                let p = sciter_dll_path.to_string_lossy().to_string();
                log::debug!("Found dll:{}, \n {:?}", p, sciter::set_library(&p));
            }
        }
    }
    // https://github.com/c-smile/sciter-sdk/blob/master/include/sciter-x-types.h
    // https://github.com/rustdesk/rustdesk/issues/132#issuecomment-886069737
    #[cfg(windows)]
    allow_err!(sciter::set_options(sciter::RuntimeOptions::GfxLayer(
        if is_session_drawn_by_gpu(args) {
            sciter::GFX_LAYER::D2D
        } else {
            sciter::GFX_LAYER::WARP
        }
    )));
    use sciter::SCRIPT_RUNTIME_FEATURES::*;
    allow_err!(sciter::set_options(sciter::RuntimeOptions::ScriptFeatures(
        ALLOW_FILE_IO as u8 | ALLOW_SOCKET_IO as u8 | ALLOW_EVAL as u8 | ALLOW_SYSINFO as u8
    )));
    let mut frame = sciter::WindowBuilder::main_window().create();
    #[cfg(windows)]
    allow_err!(sciter::set_options(sciter::RuntimeOptions::UxTheming(true)));
    frame.set_title(crate::branding::DISPLAY_NAME);
    #[cfg(target_os = "macos")]
    crate::platform::delegate::make_menubar(frame.get_host(), args.is_empty());
    #[cfg(windows)]
    crate::platform::try_set_window_foreground(frame.get_hwnd() as _);
    let page;
    if args.len() > 1 && args[0] == "--play" {
        args[0] = "--connect".to_owned();
        let path: std::path::PathBuf = (&args[1]).into();
        let id = path
            .file_stem()
            .map(|p| p.to_str().unwrap_or(""))
            .unwrap_or("")
            .to_owned();
        args[1] = id;
    }
    if args.is_empty() {
        std::thread::spawn(move || check_zombie());
        crate::common::check_software_update();
        frame.event_handler(UI {});
        frame.sciter_handler(UIHostHandler {});
        page = "index.html";
        // Start pulse audio local server.
        #[cfg(target_os = "linux")]
        std::thread::spawn(crate::ipc::start_pa);
    } else if args[0] == "--install" {
        frame.event_handler(UI {});
        frame.sciter_handler(UIHostHandler {});
        page = "install.html";
    } else if args[0] == "--cm" {
        frame.register_behavior("connection-manager", move || {
            Box::new(cm::SciterConnectionManager::new())
        });
        page = "cm.html";
        *cm::HIDE_CM.lock().unwrap() = crate::ipc::get_config("hide_cm")
            .ok()
            .flatten()
            .unwrap_or_default()
            == "true";
    } else if (args[0] == "--connect"
        || args[0] == "--file-transfer"
        || args[0] == "--port-forward"
        || args[0] == "--rdp")
        && args.len() > 1
    {
        #[cfg(windows)]
        {
            let hw = frame.get_host().get_hwnd();
            crate::platform::windows::enable_lowlevel_keyboard(hw as _);
        }
        let mut iter = args.iter();
        let Some(cmd) = iter.next() else {
            log::error!("Failed to get cmd arg");
            return;
        };
        let cmd = cmd.to_owned();
        let Some(id) = iter.next() else {
            log::error!("Failed to get id arg");
            return;
        };
        let id = id.to_owned();
        let pass = iter.next().unwrap_or(&"".to_owned()).clone();
        let args: Vec<String> = iter.map(|x| x.clone()).collect();
        frame.set_title(&id);
        #[cfg(windows)]
        frame.sciter_handler(SessionHostHandler {});
        frame.register_behavior("native-remote", move || {
            let handler =
                remote::SciterSession::new(cmd.clone(), id.clone(), pass.clone(), args.clone());
            #[cfg(not(feature = "flutter"))]
            {
                *CUR_SESSION.lock().unwrap() = Some(handler.inner());
            }
            Box::new(handler)
        });
        page = "remote.html";
    } else {
        log::error!("Wrong command: {:?}", args);
        return;
    }
    #[cfg(feature = "inline")]
    {
        let html = if page == "index.html" {
            inline::get_index()
        } else if page == "cm.html" {
            inline::get_cm()
        } else if page == "install.html" {
            inline::get_install()
        } else {
            inline::get_remote()
        };
        frame.load_html(html.as_bytes(), Some(page));
    }
    #[cfg(not(feature = "inline"))]
    frame.load_file(&format!(
        "file://{}/src/ui/{}",
        std::env::current_dir()
            .map(|c| c.display().to_string())
            .unwrap_or("".to_owned()),
        page
    ));
    let hide_cm = *cm::HIDE_CM.lock().unwrap();
    if !args.is_empty() && args[0] == "--cm" && hide_cm {
        // run_app calls expand(show) + run_loop, we use collapse(hide) + run_loop instead to create a hidden window
        frame.collapse(true);
        frame.run_loop();
        return;
    }
    frame.run_app();
}

struct UI {}

impl UI {
    fn recent_sessions_updated(&self) -> bool {
        recent_sessions_updated()
    }

    fn get_id(&self) -> String {
        ipc::get_id()
    }

    fn temporary_password(&mut self) -> String {
        temporary_password()
    }

    fn update_temporary_password(&self) {
        update_temporary_password()
    }

    fn set_permanent_password(&self, password: String) {
        let _ = set_permanent_password_with_result(password);
    }

    fn is_local_permanent_password_set(&self) -> bool {
        is_local_permanent_password_set()
    }

    fn is_permanent_password_set(&self) -> bool {
        is_permanent_password_set()
    }

    fn get_remote_id(&mut self) -> String {
        LocalConfig::get_remote_id()
    }

    fn set_remote_id(&mut self, id: String) {
        LocalConfig::set_remote_id(&id);
    }

    fn goto_install(&mut self) {
        goto_install();
    }

    fn install_me(&mut self, _options: String, _path: String) {
        install_me(_options, _path, false, false);
    }

    fn update_me(&self, _path: String) {
        update_me(_path);
    }

    fn run_without_install(&self) {
        run_without_install();
    }

    fn show_run_without_install(&self) -> bool {
        show_run_without_install()
    }

    fn get_license(&self) -> String {
        get_license()
    }

    fn get_option(&self, key: String) -> String {
        get_option(key)
    }

    fn get_local_option(&self, key: String) -> String {
        get_local_option(key)
    }

    fn set_local_option(&self, key: String, value: String) {
        set_local_option(key, value);
    }

    fn peer_has_password(&self, id: String) -> bool {
        peer_has_password(id)
    }

    fn forget_password(&self, id: String) {
        forget_password(id)
    }

    fn get_peer_option(&self, id: String, name: String) -> String {
        get_peer_option(id, name)
    }

    fn set_peer_option(&self, id: String, name: String, value: String) {
        set_peer_option(id, name, value)
    }

    fn using_public_server(&self) -> bool {
        crate::using_public_server()
    }

    fn is_incoming_only(&self) -> bool {
        hbb_common::config::is_incoming_only()
    }

    pub fn is_outgoing_only(&self) -> bool {
        hbb_common::config::is_outgoing_only()
    }

    pub fn is_custom_client(&self) -> bool {
        crate::common::is_custom_client()
    }

    pub fn is_disable_settings(&self) -> bool {
        hbb_common::config::is_disable_settings()
    }

    pub fn is_disable_account(&self) -> bool {
        hbb_common::config::is_disable_account()
    }

    pub fn is_disable_installation(&self) -> bool {
        hbb_common::config::is_disable_installation()
    }

    pub fn is_disable_ab(&self) -> bool {
        hbb_common::config::is_disable_ab()
    }

    fn get_options(&self) -> Value {
        let hashmap: HashMap<String, String> =
            serde_json::from_str(&get_options()).unwrap_or_default();
        let mut m = Value::map();
        for (k, v) in hashmap {
            m.set_item(k, v);
        }
        m
    }

    fn is_valid_ip_rule(&self, rule: String) -> bool {
        let Some((address, prefix)) = rule.split_once('/') else {
            return rule.parse::<IpAddr>().is_ok();
        };
        // IpCidr alone also accepts abbreviated IPv4 and dotted masks.
        address.parse::<IpAddr>().is_ok()
            && prefix.parse::<u8>().is_ok()
            && IpCidr::is_ip_cidr(&rule)
    }

    fn test_if_valid_server(&self, host: String, test_with_proxy: bool) -> String {
        test_if_valid_server(host, test_with_proxy)
    }

    fn get_sound_inputs(&self) -> Value {
        Value::from_iter(get_sound_inputs())
    }

    fn set_options(&self, v: Value) {
        let mut m = HashMap::new();
        for (k, v) in v.items() {
            if let Some(k) = k.as_string() {
                if let Some(v) = v.as_string() {
                    if !v.is_empty() {
                        m.insert(k, v);
                    }
                }
            }
        }
        set_options(m);
    }

    fn set_option(&self, key: String, value: String) {
        set_option(key, value);
    }

    fn install_path(&mut self) -> String {
        install_path()
    }

    fn install_options(&self) -> String {
        install_options()
    }

    fn get_socks(&self) -> Value {
        Value::from_iter(get_socks())
    }

    fn set_socks(&self, proxy: String, username: String, password: String) {
        set_socks(proxy, username, password)
    }

    fn is_installed(&self) -> bool {
        is_installed()
    }

    fn get_supported_privacy_mode_impls(&self) -> String {
        serde_json::to_string(&crate::privacy_mode::get_supported_privacy_mode_impl())
            .unwrap_or_default()
    }

    fn is_root(&self) -> bool {
        is_root()
    }

    fn is_release(&self) -> bool {
        #[cfg(not(debug_assertions))]
        return true;
        #[cfg(debug_assertions)]
        return false;
    }

    fn is_share_rdp(&self) -> bool {
        is_share_rdp()
    }

    fn set_share_rdp(&self, _enable: bool) {
        set_share_rdp(_enable);
    }

    fn is_installed_lower_version(&self) -> bool {
        is_installed_lower_version()
    }

    fn closing(&mut self, x: i32, y: i32, w: i32, h: i32) {
        crate::server::input_service::fix_key_down_timeout_at_exit();
        LocalConfig::set_size(x, y, w, h);
    }

    fn get_size(&mut self) -> Value {
        let s = LocalConfig::get_size();
        let mut v = Vec::new();
        v.push(s.0);
        v.push(s.1);
        v.push(s.2);
        v.push(s.3);
        Value::from_iter(v)
    }

    fn get_mouse_time(&self) -> f64 {
        get_mouse_time()
    }

    fn check_mouse_time(&self) {
        check_mouse_time()
    }

    fn get_connect_status(&mut self) -> Value {
        let mut v = Value::array(0);
        let x = get_connect_status();
        v.push(x.status_num);
        v.push(x.key_confirmed);
        v.push(x.id);
        v
    }

    #[inline]
    fn get_peer_value(id: String, p: PeerConfig) -> Value {
        let values = vec![
            id,
            p.info.username.clone(),
            p.info.hostname.clone(),
            p.info.platform.clone(),
            p.options.get("alias").unwrap_or(&"".to_owned()).to_owned(),
        ];
        Value::from_iter(values)
    }

    fn get_peer(&self, id: String) -> Value {
        let c = get_peer(id.clone());
        Self::get_peer_value(id, c)
    }

    fn get_fav(&self) -> Value {
        Value::from_iter(get_fav())
    }

    fn store_fav(&self, fav: Value) {
        let mut tmp = vec![];
        fav.values().for_each(|v| {
            if let Some(v) = v.as_string() {
                if !v.is_empty() {
                    tmp.push(v);
                }
            }
        });
        store_fav(tmp);
    }

    fn get_recent_sessions(&mut self) -> Value {
        // to-do: limit number of recent sessions, and remove old peer file
        let peers: Vec<Value> = PeerConfig::peers(None)
            .drain(..)
            .map(|p| Self::get_peer_value(p.0, p.2))
            .collect();
        Value::from_iter(peers)
    }

    fn get_icon(&mut self) -> String {
        get_icon()
    }

    fn remove_peer(&mut self, id: String) {
        PeerConfig::remove(&id);
    }

    fn remove_discovered(&mut self, id: String) {
        remove_discovered(id);
    }

    fn send_wol(&mut self, id: String) {
        crate::lan::send_wol(id)
    }

    fn new_remote(&mut self, id: String, remote_type: String, force_relay: bool) {
        new_remote(id, remote_type, force_relay)
    }

    fn is_process_trusted(&mut self, _prompt: bool) -> bool {
        is_process_trusted(_prompt)
    }

    fn is_can_screen_recording(&mut self, _prompt: bool) -> bool {
        is_can_screen_recording(_prompt)
    }

    fn is_installed_daemon(&mut self, _prompt: bool) -> bool {
        is_installed_daemon(_prompt)
    }

    fn get_error(&mut self) -> String {
        get_error()
    }

    fn is_login_wayland(&mut self) -> bool {
        is_login_wayland()
    }

    fn current_is_wayland(&mut self) -> bool {
        current_is_wayland()
    }

    fn get_software_update_url(&self) -> String {
        crate::SOFTWARE_UPDATE_URL.lock().unwrap().clone()
    }

    fn get_new_version(&self) -> String {
        get_new_version()
    }

    fn get_version(&self) -> String {
        get_version()
    }

    fn get_fingerprint(&self) -> String {
        get_fingerprint()
    }

    fn get_app_name(&self) -> String {
        get_app_name()
    }

    fn get_display_name(&self) -> String {
        crate::branding::DISPLAY_NAME.to_owned()
    }

    fn get_software_ext(&self) -> String {
        #[cfg(windows)]
        let p = "exe";
        #[cfg(target_os = "macos")]
        let p = "dmg";
        #[cfg(target_os = "linux")]
        let p = "deb";
        p.to_owned()
    }

    fn get_software_store_path(&self) -> String {
        let mut p = std::env::temp_dir();
        let name = crate::SOFTWARE_UPDATE_URL
            .lock()
            .unwrap()
            .split("/")
            .last()
            .map(|x| x.to_owned())
            .unwrap_or(crate::get_app_name());
        p.push(name);
        format!("{}.{}", p.to_string_lossy(), self.get_software_ext())
    }

    fn create_shortcut(&self, _id: String) {
        #[cfg(windows)]
        create_shortcut(_id)
    }

    fn discover(&self) {
        std::thread::spawn(move || {
            allow_err!(crate::lan::discover());
        });
    }

    fn get_lan_peers(&self) -> String {
        // let peers = get_lan_peers()
        //     .into_iter()
        //     .map(|mut peer| {
        //         (
        //             peer.remove("id").unwrap_or_default(),
        //             peer.remove("username").unwrap_or_default(),
        //             peer.remove("hostname").unwrap_or_default(),
        //             peer.remove("platform").unwrap_or_default(),
        //         )
        //     })
        //     .collect::<Vec<(String, String, String, String)>>();
        serde_json::to_string(&get_lan_peers()).unwrap_or_default()
    }

    fn get_uuid(&self) -> String {
        get_uuid()
    }

    fn open_url(&self, url: String) {
        #[cfg(windows)]
        let p = "explorer";
        #[cfg(target_os = "macos")]
        let p = "open";
        #[cfg(target_os = "linux")]
        let p = if std::path::Path::new("/usr/bin/firefox").exists() {
            "firefox"
        } else {
            "xdg-open"
        };
        allow_err!(std::process::Command::new(p).arg(url).spawn());
    }

    fn change_id(&self, id: String) {
        reset_async_job_status();
        let old_id = self.get_id();
        change_id_shared(id, old_id);
    }

    fn http_request(&self, url: String, method: String, body: Option<String>, header: String) {
        http_request(url, method, body, header)
    }

    fn post_request(&self, url: String, body: String, header: String) {
        post_request(url, body, header)
    }

    fn is_ok_change_id(&self) -> bool {
        hbb_common::machine_uid::get().is_ok()
    }

    fn get_async_job_status(&self) -> String {
        get_async_job_status()
    }

    fn get_http_status(&self, url: String) -> Option<String> {
        get_async_http_status(url)
    }

    fn t(&self, name: String) -> String {
        crate::client::translate(name)
    }

    fn is_xfce(&self) -> bool {
        crate::platform::is_xfce()
    }

    fn get_api_server(&self) -> String {
        get_api_server()
    }

    fn has_hwcodec(&self) -> bool {
        has_hwcodec()
    }

    fn has_vram(&self) -> bool {
        has_vram()
    }

    fn get_langs(&self) -> String {
        get_langs()
    }

    fn video_save_directory(&self, root: bool) -> String {
        video_save_directory(root)
    }

    fn handle_relay_id(&self, id: String) -> String {
        handle_relay_id(&id).to_owned()
    }

    fn get_login_device_info(&self) -> String {
        get_login_device_info_json()
    }

    fn support_remove_wallpaper(&self) -> bool {
        support_remove_wallpaper()
    }

    fn has_valid_2fa(&self) -> bool {
        has_valid_2fa()
    }

    fn generate2fa(&self) -> String {
        generate2fa()
    }

    pub fn verify2fa(&self, code: String) -> bool {
        verify2fa(code)
    }

    fn verify_login(&self, raw: String, id: String) -> bool {
        crate::verify_login(&raw, &id)
    }

    fn generate_2fa_img_src(&self, data: String) -> String {
        let v = qrcode_generator::to_png_to_vec(data, qrcode_generator::QrCodeEcc::Low, 128)
            .unwrap_or_default();
        let s = hbb_common::sodiumoxide::base64::encode(
            v,
            hbb_common::sodiumoxide::base64::Variant::Original,
        );
        format!("data:image/png;base64,{s}")
    }

    pub fn check_hwcodec(&self) {
        check_hwcodec()
    }

    fn is_option_fixed(&self, key: String) -> bool {
        crate::ui_interface::is_option_fixed(&key)
    }

    fn get_builtin_option(&self, key: String) -> String {
        crate::ui_interface::get_builtin_option(&key)
    }

    fn is_remote_modify_enabled_by_control_permissions(&self) -> String {
        match crate::ui_interface::is_remote_modify_enabled_by_control_permissions() {
            Some(true) => "true",
            Some(false) => "false",
            None => "",
        }
        .to_string()
    }
}

impl sciter::EventHandler for UI {
    sciter::dispatch_script_call! {
        fn t(String);
        fn get_api_server();
        fn is_xfce();
        fn using_public_server();
        fn is_custom_client();
        fn is_outgoing_only();
        fn is_incoming_only();
        fn is_disable_settings();
        fn is_disable_account();
        fn is_disable_installation();
        fn is_disable_ab();
        fn get_id();
        fn temporary_password();
        fn update_temporary_password();
        fn set_permanent_password(String);
        fn is_local_permanent_password_set();
        fn is_permanent_password_set();
        fn get_remote_id();
        fn set_remote_id(String);
        fn closing(i32, i32, i32, i32);
        fn get_size();
        fn new_remote(String, String, bool);
        fn send_wol(String);
        fn remove_peer(String);
        fn remove_discovered(String);
        fn get_connect_status();
        fn get_mouse_time();
        fn check_mouse_time();
        fn get_recent_sessions();
        fn get_peer(String);
        fn get_fav();
        fn store_fav(Value);
        fn recent_sessions_updated();
        fn get_icon();
        fn install_me(String, String);
        fn is_installed();
        fn get_supported_privacy_mode_impls();
        fn is_root();
        fn is_release();
        fn set_socks(String, String, String);
        fn get_socks();
        fn is_share_rdp();
        fn set_share_rdp(bool);
        fn is_installed_lower_version();
        fn install_path();
        fn install_options();
        fn goto_install();
        fn is_process_trusted(bool);
        fn is_can_screen_recording(bool);
        fn is_installed_daemon(bool);
        fn get_error();
        fn is_login_wayland();
        fn current_is_wayland();
        fn get_options();
        fn get_option(String);
        fn get_local_option(String);
        fn set_local_option(String, String);
        fn get_peer_option(String, String);
        fn peer_has_password(String);
        fn forget_password(String);
        fn set_peer_option(String, String, String);
        fn get_license();
        fn is_valid_ip_rule(String);
        fn test_if_valid_server(String, bool);
        fn get_sound_inputs();
        fn set_options(Value);
        fn set_option(String, String);
        fn get_software_update_url();
        fn get_new_version();
        fn get_version();
        fn get_fingerprint();
        fn update_me(String);
        fn show_run_without_install();
        fn run_without_install();
        fn get_app_name();
        fn get_display_name();
        fn get_software_store_path();
        fn get_software_ext();
        fn open_url(String);
        fn change_id(String);
        fn get_async_job_status();
        fn post_request(String, String, String);
        fn is_ok_change_id();
        fn create_shortcut(String);
        fn discover();
        fn get_lan_peers();
        fn get_uuid();
        fn has_hwcodec();
        fn has_vram();
        fn get_langs();
        fn video_save_directory(bool);
        fn handle_relay_id(String);
        fn get_login_device_info();
        fn support_remove_wallpaper();
        fn has_valid_2fa();
        fn generate2fa();
        fn generate_2fa_img_src(String);
        fn verify2fa(String);
        fn check_hwcodec();
        fn verify_login(String, String);
        fn is_option_fixed(String);
        fn get_builtin_option(String);
        fn is_remote_modify_enabled_by_control_permissions();
    }
}

impl sciter::host::HostHandler for UIHostHandler {
    fn on_graphics_critical_failure(&mut self) {
        log::error!("Critical rendering error: e.g. DirectX gfx driver error. Most probably bad gfx drivers.");
    }
}

/// Local option, on unless it is "N". Only session windows use it: if a graphics driver
/// draws them black, the main window still works and can turn it off.
#[cfg(windows)]
const OPTION_SESSION_GPU: &str = "session-gpu-drawing";

#[cfg(windows)]
fn is_session_drawn_by_gpu(args: &[String]) -> bool {
    args.first().map_or(false, |arg| arg == "--connect")
        && get_local_option(OPTION_SESSION_GPU.to_owned()) != "N"
}

#[cfg(windows)]
struct SessionHostHandler {}

#[cfg(windows)]
impl sciter::host::HostHandler for SessionHostHandler {
    fn on_graphics_critical_failure(&mut self) {
        log::error!("The graphics driver failed, the next session is drawn by the CPU");
        set_local_option(OPTION_SESSION_GPU.to_owned(), "N".to_owned());
    }
}

#[cfg(not(target_os = "linux"))]
fn get_sound_inputs() -> Vec<String> {
    let mut out = Vec::new();
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = cpal::default_host();
    if let Ok(devices) = host.devices() {
        for device in devices {
            if device.default_input_config().is_err() {
                continue;
            }
            if let Ok(name) = device.name() {
                out.push(name);
            }
        }
    }
    out
}

#[cfg(target_os = "linux")]
fn get_sound_inputs() -> Vec<String> {
    crate::platform::linux::get_pa_sources()
        .drain(..)
        .map(|x| x.1)
        .collect()
}

// sacrifice some memory
pub fn value_crash_workaround(values: &[Value]) -> Arc<Vec<Value>> {
    let persist = Arc::new(values.to_vec());
    STUPID_VALUES.lock().unwrap().push(persist.clone());
    persist
}

pub fn get_icon() -> String {
    // 128x128
    #[cfg(target_os = "macos")]
    // 128x128 on 160x160 canvas, then shrink to 128, mac looks better with padding
    {
        "data:image/png;base64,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".into()
    }
    #[cfg(not(target_os = "macos"))] // 128x128 no padding
    {
        "data:image/png;base64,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".into()
    }
}

#[cfg(test)]
mod tests {
    use super::UI;

    #[test]
    fn ip_list_accepts_only_complete_addresses_and_valid_prefixes() {
        let ui = UI {};
        for rule in ["0.0.0.0/0", "::/0", "::ffff:192.0.2.0/120"] {
            assert!(ui.is_valid_ip_rule(rule.into()), "{rule}");
        }
        for rule in ["192", "192/8", "192.0.2.7/33", "2001:db8:::1", "::/129"] {
            assert!(!ui.is_valid_ip_rule(rule.into()), "{rule}");
        }
    }
}
