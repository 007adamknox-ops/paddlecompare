//! Non-destructive project data model. Nothing here touches pixels or decoders:
//! sources are referenced by path and every cut, gate and annotation is plain
//! metadata in normalised frame coordinates.

mod banks;
mod calibration;
mod clip;
pub mod coaching;
mod cut;
mod geometry;
pub mod kinematics;
mod lens;
pub mod perfect;
mod project;
mod run;
mod setup;
mod shape;
mod source;
mod speed;
mod stops;
pub mod strokes;
mod telestrator;
pub mod timeline;
pub mod warp;
mod zoom;

pub use banks::ClickedBanks;
pub use calibration::{Calibration, Ruler, WorldMapper};
pub use clip::{ClipCut, ClipId, CopyParts, HullKeyFrame};
pub use coaching::{
    MomentNote, NoteSize, NoteVoice, NoteWords, NotesPlaying, OfficialResult, OfficialStatus,
    PenPace, SeenNote, TalkView, VoiceOver, all_there, notes_playing,
};
#[cfg(feature = "ffmpeg")]
pub use cut::VideoPart;
pub use geometry::{LineSeg, NormRect, Pt, angle_at, segment_crossing};
pub use lens::{Lens, Moved};
pub use project::{
    BlendMode, ClipGroup, ComparisonLayer, LayerSample, PROJECT_FORMAT_VERSION, Project, Timing,
    ZoomView, fnv1a, video_file_name,
};
pub use run::{BoatClass, Discipline, PenaltyStatus, RunMetadata};
pub use setup::{
    CameraSetup, GateKind, TriggerGate, TriggerMarker, WaterFeatureKind, WaterFeatureOverlay,
};
pub use shape::{Framed, Framing, Part, Shape, Shapes, fit_in, largest, part_shown, same_shape};
pub use source::{FrameRate, SourceId, SourceVideo};
pub use speed::{Pace, SPEEDS, SpeedPart};
pub use stops::{NoteStop, Reel, Said, note_stops, stops_on_way};
pub use telestrator::{Annotation, TelestratorShape};
pub use warp::Warp;
pub use zoom::{MAX_ZOOM, ZoomMode, ZoomPath};
