//! Ladybird 2026.53.0, commit 8c03b3a8. IDs follow declaration order in Services/Hub.
//! Each request with a response reserves two consecutive IDs.

// HubServer.ipc
pub mod server {
    pub const INITIALIZE: u32 = 1;
    pub const INITIALIZE_REPLY: u32 = 2;
    pub const CREATE_VIEW: u32 = 3;
    pub const CREATE_VIEW_REPLY: u32 = 4;
    pub const UI_DID_START: u32 = 7;
    pub const SESSION_HISTORY_SNAPSHOT: u32 = 46;
    pub const SESSION_HISTORY_SNAPSHOT_REPLY: u32 = 47;
    pub const RESTORE_SESSION_HISTORY: u32 = 48;
    pub const RESTORE_SESSION_HISTORY_REPLY: u32 = 49;
    pub const KEEP_STATE_FOR_DISCARDING: u32 = 50;
    pub const KEEP_STATE_FOR_DISCARDING_REPLY: u32 = 51;
    pub const RESTORE_DISCARDED_STATE: u32 = 52;
    pub const DECLINE_DISCARD: u32 = 53;
    pub const FORGET_DISCARDED_STATE: u32 = 57;
    pub const LOAD_HELD_NAVIGATION: u32 = 68;
    pub const TRAVERSE_THE_HISTORY_BY_DELTA: u32 = 70;
    pub const SET_REPORTS_SESSION_HISTORY: u32 = 89;
    pub const PREPARE_FOR_IMMEDIATE_CLOSE: u32 = 105;
    pub const UPDATE_SETTINGS: u32 = 148;
    pub const DESTROY_VIEW: u32 = 150;
    pub const SET_VIEWPORT: u32 = 151;
    pub const RELEASE_BACKING_STORE: u32 = 155;
    pub const ENQUEUE_KEY_EVENT: u32 = 157;
    pub const ENQUEUE_MOUSE_EVENT: u32 = 158;
    pub const LOAD: u32 = 161;
    pub const SET_SYSTEM_VISIBILITY_STATE: u32 = 167;
    pub const SET_PINNED: u32 = 169;
    pub const SET_CURRENT_TAB_OF_WINDOW: u32 = 170;
    pub const SET_PRESENTS_FROM_CPU_MEMORY: u32 = 171;
    pub const SET_HAS_SYSTEM_FOCUS: u32 = 184;
    pub const RELOAD: u32 = 188;
    pub const STOP_LOADING: u32 = 189;
    pub const COPY_SELECTION: u32 = 192;
    pub const CUT_SELECTION: u32 = 193;
    pub const SELECT_ALL: u32 = 195;
    pub const ZOOM_IN: u32 = 199;
    pub const ZOOM_OUT: u32 = 200;
    pub const RESET_ZOOM: u32 = 201;
    pub const SET_MARKED_TEXT_FROM_INPUT_METHOD: u32 = 218;
    pub const COMMIT_TEXT_FROM_INPUT_METHOD: u32 = 219;
    pub const DENY_FULLSCREEN_WINDOW: u32 = 225;
}

// HubClient.ipc
pub mod client {
    pub const APP_OPEN_URL_IN_NEW_TAB: u32 = 74;
    pub const APP_OPEN_URL_IN_NEW_WINDOW: u32 = 75;
    pub const APP_OPEN_NAVIGATION_IN_NEW_TAB: u32 = 76;
    pub const APP_OPEN_NAVIGATION_IN_NEW_WINDOW: u32 = 77;
    pub const APP_SET_CLIPBOARD_TEXT: u32 = 78;
    pub const APP_INSERT_CLIPBOARD_ITEM: u32 = 79;
    pub const APP_DID_CLEAR_HISTORY_SINCE: u32 = 81;
    pub const APP_OPEN_VIEW_IN_NEW_TAB: u32 = 87;
    pub const APP_DISPLAY_ERROR_DIALOG: u32 = 100;
    pub const APP_READ_CLIPBOARD_TEXT: u32 = 105;
    pub const APP_READ_CLIPBOARD_ITEM: u32 = 107;
    pub const SETTINGS_CHANGED: u32 = 112;
    pub const REFRESH_EXTENSION_MENU: u32 = 117;
    pub const FAVICON_CHANGE: u32 = 123;
    pub const REQUEST_BEFORE_UNLOAD: u32 = 124;
    pub const REQUEST_EXTERNAL_URL_CONFIRMATION: u32 = 126;
    pub const REQUEST_PERMISSION: u32 = 128;
    pub const REQUEST_PASSKEY_CHOICE: u32 = 130;
    pub const REQUEST_PIN: u32 = 136;
    pub const REQUEST_DATE_PICKER: u32 = 139;
    pub const OPEN_NEW_VIEW: u32 = 142;
    pub const INSTALL_BACKING_STORES: u32 = 146;
    pub const ADD_BACKING_STORES: u32 = 147;
    pub const RETIRE_BACKING_STORES: u32 = 148;
    pub const PRESENT_BACKING_STORE: u32 = 149;
    pub const ACCEPT_PRESENTED_BACKING_STORE: u32 = 150;
    pub const CLEAR_BACKING_STORES: u32 = 153;
    pub const FINISH_HANDLING_KEY_EVENT: u32 = 156;
    pub const RELEASE_INPUT: u32 = 159;
    pub const STATE_CHANGED: u32 = 160;
    pub const ACTIVATE_TAB: u32 = 162;
    pub const ACTIVATE_TAB_AND_WINDOW: u32 = 163;
    pub const CLOSE: u32 = 164;
    pub const DISCARD: u32 = 166;
    pub const LINK_HOVER: u32 = 167;
    pub const LINK_UNHOVER: u32 = 168;
    pub const TITLE_CHANGE: u32 = 169;
    pub const URL_CHANGE: u32 = 170;
    pub const LOADING_STATE_CHANGE: u32 = 171;
    pub const CURSOR_CHANGE: u32 = 174;
    pub const REQUEST_ALERT: u32 = 179;
    pub const REQUEST_CONFIRM: u32 = 181;
    pub const REQUEST_PROMPT: u32 = 183;
    pub const REQUEST_AUTHENTICATION: u32 = 186;
    pub const FULLSCREEN_WINDOW: u32 = 203;
    pub const REQUEST_DISPLAY_CAPTURE_CHOICE: u32 = 208;
    pub const REQUEST_PASTE_CONFIRMATION: u32 = 210;
    pub const REQUEST_SELECT_DROPDOWN: u32 = 216;
    pub const CRASH_OVERLAY_STATE_CHANGE: u32 = 224;
    pub const COMPOSITOR_LAYERS_CHANGE: u32 = 227;
}
