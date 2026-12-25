//! Windows platform integration (spec §1/§2): keyring (Credential Manager),
//! DPAPI, tray, hotkeys, and the notch-panel window recipe (D-011).
pub mod applog;
pub mod dpapi;
pub mod keyring;
pub mod netlog;
pub mod notify;
pub mod oauth;
pub mod providers;
pub mod shell;
