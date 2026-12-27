//! Register the Studio panels after shared styles and before the root layout.

use makepad_widgets::{ScriptValue, ScriptVm};

mod styles;
mod hub;
mod intake;
mod allocate;
mod adapt;
mod ship;
mod stage;
mod conversation;
mod dialogs;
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
    shell::script_mod(vm)
}
