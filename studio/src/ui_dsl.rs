//! Register the Studio panels after shared styles and before the root layout.
//!
//! Repeated rows share one list of widget IDs with their event handlers.
//! Each panel macro expands its layout and Rust lookup tables together.

use makepad_widgets::{ScriptValue, ScriptVm};

mod styles;
pub(crate) mod hub;
pub(crate) mod intake;
pub(crate) mod allocate;
pub(crate) mod adapt;
pub(crate) mod ship;
pub(crate) mod stage;
pub(crate) mod conversation;
pub(crate) mod dialogs;
pub(crate) mod quote;
mod shell;

pub fn script_mod(vm: &mut ScriptVm) -> ScriptValue {
    styles::script_mod(vm);
    hub::script_mod(vm);
    intake::script_mod(vm);
    allocate::script_mod(vm);
    adapt::script_mod(vm);
    ship::script_mod(vm);
    stage::script_mod(vm);
    conversation::script_mod(vm);
    dialogs::script_mod(vm);
    quote::script_mod(vm);
    shell::script_mod(vm)
}
