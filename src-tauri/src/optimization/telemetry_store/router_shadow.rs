use std::{fmt, time::Duration as StdDuration};

use chrono::{DateTime, Duration, SecondsFormat, Utc};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub(crate) const ROUTER_SHADOW_SCHEMA_VERSION: u32 = 1;
pub(crate) const MAX_ROUTER_SHADOW_RUNS_PER_GENERATION: i64 = 256;
pub(crate) const ROUTER_SHADOW_COMPLETION_WINDOW_HOURS: i64 = 24;
const ROUTER_SHADOW_COMPLETION_WINDOW_MS: u64 =
    ROUTER_SHADOW_COMPLETION_WINDOW_HOURS as u64 * 60 * 60 * 1_000;

const SQLITE_BUSY_TIMEOUT_SECONDS: u64 = 5;
const DECISION_ID_PREFIX: &str = "router-shadow-decision-";
const RUN_ID_PREFIX: &str = "router-run-";
const COMPLETION_ID_PREFIX: &str = "router-shadow-completion-";

#[derive(Debug)]
pub(crate) enum RouterShadowStoreError {
    Validation(String),
    DuplicateDecision,
    DuplicateCompletion,
    UnknownDecision,
    Expired,
    Corrupt(String),
    Sql(rusqlite::Error),
}

impl fmt::Display for RouterShadowStoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Validation(message) => {
                write!(formatter, "invalid Router shadow record: {message}")
            }
            Self::DuplicateDecision => formatter.write_str("Router shadow decision already exists"),
            Self::DuplicateCompletion => {
                formatter.write_str("Router shadow run already has a completion")
            }
            Self::UnknownDecision => formatter.write_str("Router shadow decision is unknown"),
            Self::Expired => {
                formatter.write_str("Router shadow decision expired before completion")
            }
            Self::Corrupt(message) => write!(formatter, "corrupt Router shadow state: {message}"),
            Self::Sql(error) => write!(formatter, "Router shadow SQLite error: {error}"),
        }
    }
}

impl std::error::Error for RouterShadowStoreError {}

impl From<rusqlite::Error> for RouterShadowStoreError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sql(error)
    }
}

macro_rules! fixed_enum {
    ($name:ident { $($variant:ident => $value:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
        pub(crate) enum $name {
            $(#[serde(rename = $value)] $variant),+
        }

        impl $name {
            fn as_db(self) -> &'static str {
                match self {
                    $(Self::$variant => $value),+
                }
            }

            fn from_db(value: &str) -> Result<Self, RouterShadowStoreError> {
                match value {
                    $($value => Ok(Self::$variant),)+
                    _ => Err(RouterShadowStoreError::Corrupt(format!(
                        "unknown {} value",
                        stringify!($name)
                    ))),
                }
            }
        }
    };
}

fixed_enum!(RouterShadowSource {
    NativeProxyDirect => "native_proxy_direct",
});

fixed_enum!(RouterShadowMode {
    ObserveOnly => "observe_only",
});

fixed_enum!(RouterShadowClientClass {
    Codex => "codex",
    ClaudeCode => "claude_code",
    Cursor => "cursor",
    Continue => "continue",
    Aider => "aider",
    OtherManaged => "other_managed",
    Unknown => "unknown",
});

fixed_enum!(RouterShadowRequestClass {
    OpenAiResponses => "openai_responses",
    OpenAiChatCompletions => "openai_chat_completions",
    AnthropicMessages => "anthropic_messages",
});

fixed_enum!(RouterShadowDecisionStage {
    Observe => "observe",
});

fixed_enum!(RouterShadowTaskClass {
    CodeGeneration => "code_generation",
    CodeReview => "code_review",
    Debugging => "debugging",
    Planning => "planning",
    Research => "research",
    General => "general",
    Unclassified => "unclassified",
});

fixed_enum!(RouterShadowTaskClassificationSource {
    FixedRules => "fixed_rules",
    Unclassified => "unclassified",
});

fixed_enum!(RouterShadowFeature {
    Streaming => "streaming",
    Tools => "tools",
    ParallelTools => "parallel_tools",
    StructuredOutput => "structured_output",
    Vision => "vision",
});

impl RouterShadowFeature {
    const fn canonical_rank(self) -> u8 {
        match self {
            Self::Streaming => 0,
            Self::Tools => 1,
            Self::ParallelTools => 2,
            Self::StructuredOutput => 3,
            Self::Vision => 4,
        }
    }
}

fixed_enum!(RouterShadowStreamingIntent {
    Streaming => "streaming",
    Unary => "unary",
    Unknown => "unknown",
    HeaderBodyMismatch => "header_body_mismatch",
});

fixed_enum!(RouterShadowExecutionModelInvariant {
    PreserveRequested => "preserve_requested",
});

fixed_enum!(RouterShadowModelProvenance {
    VerifiedEndpointCatalog => "verified_endpoint_catalog",
    ProviderResponseCatalogMatch => "provider_response_catalog_match",
});

fixed_enum!(RouterShadowTransport {
    DirectOpenAi => "direct_open_ai",
    DirectAnthropic => "direct_anthropic",
});

fixed_enum!(RouterShadowOutcome {
    Completed => "completed",
    HttpError => "http_error",
    ConnectFailure => "connect_failure",
    StreamFailure => "stream_failure",
    ClientDisconnected => "client_disconnected",
    Timeout => "timeout",
    IntegrityFailure => "integrity_failure",
    ClockAnomaly => "clock_anomaly",
});

fixed_enum!(RouterShadowCostEvidenceState {
    Unavailable => "unavailable",
    ProviderReported => "provider_reported",
});

fixed_enum!(RouterShadowQualityEvidenceState {
    NotCollected => "not_collected",
});

fixed_enum!(RouterShadowReworkEvidenceState {
    NotCollected => "not_collected",
});

fixed_enum!(RouterShadowFailureClass {
    HttpStatus => "http_status",
    Connect => "connect",
    Timeout => "timeout",
    UpstreamRead => "upstream_read",
    DownstreamWrite => "downstream_write",
    ClientDisconnect => "client_disconnect",
    Integrity => "integrity",
    ClockRollback => "clock_rollback",
});

fixed_enum!(RouterShadowClockEvidence {
    WallClockObserved => "wall_clock_observed",
    MonotonicObserved => "monotonic_observed",
    ClockRollbackDetected => "clock_rollback_detected",
});

mod completion;
mod decision_store;
mod load;
mod model;
mod schema;
mod support;

pub(crate) use completion::*;
pub(crate) use decision_store::*;
pub(crate) use load::*;
pub(crate) use model::*;
pub(crate) use schema::*;
