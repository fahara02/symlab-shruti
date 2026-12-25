//! The dictation: runs one command at a time, keeps the durable state and the work in hand,
//! and checks its own rules after every step.

pub mod advance;
pub mod changes;
pub mod commit;
pub mod deadline;
pub mod durable;
pub mod history;
pub mod host_commands;
pub mod machine;
pub mod person_commands;
pub mod readiness;
pub mod results;
pub mod sound_commands;
pub mod spoken_changes;
pub mod stepper;
pub mod trailing;
pub mod voice;
pub mod work;
