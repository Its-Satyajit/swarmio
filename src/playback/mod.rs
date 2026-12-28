pub mod controller;
pub mod events;
pub mod wake;

pub use crate::ffi::backend::Mpv;
pub use crate::ffi::platform::render_surface::EmbeddedSurface;
pub use crate::ffi::platform::software_surface::{SoftwareRenderSurface, software_render_size};
pub use controller::PlayerController;
pub use events::{PlayerEvent, PlayerEvents, PropertyValue};
