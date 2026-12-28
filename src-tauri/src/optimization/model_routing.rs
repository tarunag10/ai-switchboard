use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use crate::storage::{app_data_dir, config_file};

pub(crate) use super::model_routing_completion::{
    new_completion_handle, validate_completion_handle_input, CompletedModelRoutingRun,
    ModelRoutingCompletionHandle, ModelRoutingCompletionMetrics, PendingModelRoutingCompletion,
    MAX_COMPLETED_MODEL_ROUTING_RUNS, MAX_PENDING_MODEL_ROUTING_COMPLETION_HANDLES,
    MODEL_ROUTING_COMPLETION_HANDLE_TTL_SECS,
};

mod evidence;
mod helpers;
mod policy;
mod routing;

pub(crate) use evidence::*;
pub(crate) use helpers::*;
pub(crate) use policy::*;
pub(crate) use routing::*;

#[cfg(test)]
#[path = "model_routing_tests.rs"]
mod tests;
