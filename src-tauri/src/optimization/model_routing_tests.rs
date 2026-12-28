use super::*;

fn input() -> ModelRouteInput {
    ModelRouteInput {
        client: "codex".to_string(),
        task: "format imports and lint".to_string(),
        requested_model: "frontier".to_string(),
        cheap_model: "fast/local".to_string(),
        capable_model: "frontier".to_string(),
        enabled: true,
    }
}

#[path = "model_routing_tests/evidence.rs"]
mod evidence;
#[path = "model_routing_tests/routing.rs"]
mod routing;
