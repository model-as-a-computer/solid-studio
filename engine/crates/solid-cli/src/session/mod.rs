//! Implementations of EngineSession grouped by operation.
mod assembly;
pub(crate) mod comparison;
mod cad;
mod design;
mod fabrication;
mod fit;
mod flow;
mod processes;
mod projects;
mod studies;
#[cfg(test)]
mod tests;
mod view;
