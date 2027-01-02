// WebKitGTK 6.0 is opened with dlopen when the first HTML page is displayed. The client starts,
// edits and syncs on a system without it, and no web process exists before that moment.
// The signatures follow the WebKitGTK 6.0, JavaScriptCore 6.0 and libsoup 3 headers.
use std::{
    ffi::{c_char, c_int, c_uint, c_void},
    sync::OnceLock,
};

pub(crate) type Raw = *mut c_void;
type Text = *const c_char;
type Flag = c_int;

unsafe extern "C" {
    fn dlopen(file: Text, mode: c_int) -> Raw;
    fn dlsym(handle: Raw, symbol: Text) -> Raw;
}
const RTLD_NOW: c_int = 2;

pub(crate) const PROXY_CUSTOM: c_int = 2;
pub(crate) const TOP_FRAME: c_int = 1;
pub(crate) const DOCUMENT_START: c_int = 0;
pub(crate) const HEADERS_RESPONSE: c_int = 1;
pub(crate) const POLICY_NAVIGATION: c_int = 0;
pub(crate) const POLICY_RESPONSE: c_int = 2;

pub(crate) type SchemeCallback = unsafe extern "C" fn(request: Raw, data: Raw);

macro_rules! library {
    ($(fn $name:ident($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        pub(crate) struct Library {
            $(pub $name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
        }
        impl Library {
            // Every symbol must be present: a partial library is treated as a missing one.
            unsafe fn load(handle: Raw) -> Option<Self> {
                Some(Self {
                    $($name: {
                        let symbol = unsafe { dlsym(handle, concat!(stringify!($name), "\0").as_ptr().cast()) };
                        if symbol.is_null() {
                            return None;
                        }
                        unsafe {
                            std::mem::transmute::<Raw, unsafe extern "C" fn($($arg),*) $(-> $ret)?>(symbol)
                        }
                    },)*
                })
            }
        }
    };
}

pub(crate) use library as signatures;

library! {
    fn webkit_web_view_get_type() -> usize;
    fn webkit_web_view_load_uri(Raw, Text);
    fn webkit_web_view_evaluate_javascript(Raw, Text, isize, Text, Text, Raw, Raw, Raw);
    fn webkit_web_view_terminate_web_process(Raw);
    fn webkit_settings_new() -> Raw;
    fn webkit_web_context_new() -> Raw;
    fn webkit_web_context_register_uri_scheme(Raw, Text, SchemeCallback, Raw, Raw);
    fn webkit_web_context_get_security_manager(Raw) -> Raw;
    fn webkit_security_manager_register_uri_scheme_as_secure(Raw, Text);
    fn webkit_network_session_new_ephemeral() -> Raw;
    fn webkit_network_session_set_proxy_settings(Raw, c_int, Raw);
    fn webkit_network_proxy_settings_new(Text, *const Text) -> Raw;
    fn webkit_network_proxy_settings_free(Raw);
    fn webkit_download_cancel(Raw);
    fn webkit_user_content_manager_new() -> Raw;
    fn webkit_user_content_manager_add_script(Raw, Raw);
    fn webkit_user_content_manager_register_script_message_handler(Raw, Text, Text) -> Flag;
    fn webkit_user_script_new(Text, c_int, c_int, *const Text, *const Text) -> Raw;
    fn webkit_user_script_unref(Raw);
    fn webkit_policy_decision_use(Raw);
    fn webkit_policy_decision_ignore(Raw);
    fn webkit_navigation_policy_decision_get_navigation_action(Raw) -> Raw;
    fn webkit_navigation_action_get_request(Raw) -> Raw;
    fn webkit_response_policy_decision_get_request(Raw) -> Raw;
    fn webkit_uri_request_get_uri(Raw) -> Text;
    fn webkit_permission_request_deny(Raw);
    fn webkit_file_chooser_request_cancel(Raw);
    fn webkit_uri_scheme_request_get_uri(Raw) -> Text;
    fn webkit_uri_scheme_request_get_http_method(Raw) -> Text;
    fn webkit_uri_scheme_request_get_web_view(Raw) -> Raw;
    fn webkit_uri_scheme_request_finish_with_response(Raw, Raw);
    fn webkit_uri_scheme_response_new(Raw, i64) -> Raw;
    fn webkit_uri_scheme_response_set_status(Raw, c_uint, Text);
    fn webkit_uri_scheme_response_set_content_type(Raw, Text);
    fn webkit_uri_scheme_response_set_http_headers(Raw, Raw);
    fn jsc_value_to_json(Raw, c_uint) -> *mut c_char;
    fn soup_message_headers_new(c_int) -> Raw;
    fn soup_message_headers_append(Raw, Text, Text);
}

// JavaScriptCore and libsoup are dependencies of the WebKitGTK library: dlsym finds their
// symbols through its handle.
pub(crate) fn library() -> Option<&'static Library> {
    static LIBRARY: OnceLock<Option<Library>> = OnceLock::new();
    LIBRARY
        .get_or_init(|| {
            let handle = unsafe { dlopen(c"libwebkitgtk-6.0.so.4".as_ptr(), RTLD_NOW) };
            if handle.is_null() {
                return None;
            }
            unsafe { Library::load(handle) }
        })
        .as_ref()
}
