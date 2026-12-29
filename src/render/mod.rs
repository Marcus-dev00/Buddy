//! GPU-accelerated rendering layer: Direct3D11 + Direct2D + DirectWrite + Windows.UI.Composition.

pub mod device;
pub mod island;

pub use device::RenderDevice;
pub use island::IslandVisual;
