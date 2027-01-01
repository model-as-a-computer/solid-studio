//! Universal Generative Hardware Design Studio (`solid-studio` v3.0 / ADR-16..24).

pub use makepad_widgets;
use makepad_widgets::*;

pub mod agent_setup;
pub mod app;
pub mod cad_loader;
pub mod codex_bridge;
pub mod dial_gauge;
pub mod dock_splitter;
pub mod drawing_view;
pub mod fab_beads;
mod mcp_transport;
pub mod model;
mod pack;
mod document_files;
pub mod monte_carlo_chart;
pub mod octos_bridge;
pub mod paths;
pub mod screen_capture;
pub mod screen_picker;
pub mod sla_slicer;
pub mod state;
pub mod section_track;
pub mod tco_chart;
pub mod twin_bridge;
pub mod ui_dsl;
pub mod v3_engine;
pub mod viewport3d;

pub use app::App;

script_mod! {
    use mod.prelude.fab.*
    use mod.widgets.*

    startup() do #(App::script_component(vm)){
        ui: Root{
            main_window := Window{
                window.title: "Solid Studio v3.0 — 通用硬件生成式设计工作台"
                window.inner_size: vec2(1440, 900)
                pass +: { clear_color: #x242427 }
                body +: {
                    padding: 0
                    margin: 0
                    spacing: 0
                    studio := SolidStudioRoot{}
                }
            }
        }
    }
}
