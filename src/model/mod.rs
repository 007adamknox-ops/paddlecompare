//! Non-destructive project data model. Nothing here touches pixels or decoders:
//! sources are referenced by path and every cut, gate and annotation is plain
//! metadata in normalised frame coordinates.

mod calibration;
mod clip;
#[allow(dead_code)] // until the three parts of 0.2.0 are together
mod coaching;
mod cut;
mod geometry;
pub mod kinematics;
pub mod perfect;
mod project;
mod run;
mod setup;
mod source;
pub mod strokes;
mod telestrator;
pub mod timeline;
mod zoom;

pub use calibration::{Calibration, Ruler, WorldMapper};
pub use clip::{ClipCut, ClipId, CopyParts, HullKeyFrame};
#[allow(unused_imports)] // until the three parts of 0.2.0 are together
pub use coaching::{
    MomentNote, OfficialResult, OfficialStatus, PictureCue, SpokenDrawing, TalkView, ViewCue,
    VoiceOver,
};
#[cfg(feature = "ffmpeg")]
pub use cut::VideoPart;
pub use geometry::{LineSeg, NormRect, Pt, angle_at, segment_crossing};
pub use project::{
    BlendMode, ClipGroup, ComparisonLayer, LayerSample, Project, Timing, ZoomView, fnv1a,
    video_file_name,
};
pub use run::{BoatClass, Discipline, PenaltyStatus, RunMetadata};
pub use setup::{
    CameraSetup, GateKind, TriggerGate, TriggerMarker, WaterFeatureKind, WaterFeatureOverlay,
};
pub use source::{FrameRate, SourceId, SourceVideo};
pub use telestrator::{Annotation, TelestratorShape};
pub use zoom::{MAX_ZOOM, ZoomMode, ZoomPath, zoom_rect};
