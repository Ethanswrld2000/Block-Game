//! Block and chunk data shared by the client and, later, a server.
//!
//! Nothing in this crate knows about rendering or Bevy. Keep it that way:
//! it is what makes multiplayer possible later without a rewrite.

pub mod block;
pub mod chips;
pub mod chunk;
pub mod coords;
pub mod fell;
pub mod light;
pub mod mesher;
pub mod raycast;
pub mod room;
pub mod save;
pub mod tiles;

pub use block::{Axis, BlockDef, BlockId, BlockRegistry, Chip, Model, Notch, Shape, Side, TreePart, CHIP_STAGES, NOTCH_STAGES};
pub use chunk::Chunk;
pub use coords::{BlockPos, ChunkPos, CHUNK_SIZE, CHUNK_SIZE_I32};
pub use mesher::{Face, PaddedChunk, Quad};
pub use tiles::TileSheet;
