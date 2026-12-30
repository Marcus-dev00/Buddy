//! GPU-accelerated rendering layer: Direct3D11 + Direct2D + DirectWrite + Windows.UI.Composition.

pub mod acrylic;
pub mod device;
pub mod island;

pub use acrylic::create_frosted_backdrop_brush;
pub use device::RenderDevice;
pub use island::{ContentTransition, IslandVisual};
