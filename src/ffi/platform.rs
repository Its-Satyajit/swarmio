//! Platform integration surfaces: X11 child windows and CPU frame rendering.

pub mod render_surface;
pub mod software_surface;

pub use render_surface::EmbeddedSurface;
pub use software_surface::{SoftwareRenderSurface, software_render_size};
