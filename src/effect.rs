use std::time::Instant;

use crate::digest::PreparedDigest;
use crate::model::MessageRow;

#[derive(Debug, Clone)]
#[expect(dead_code, reason = "fields read by effect executor via pattern match")]
pub enum Effect {
    Desktop(crate::message_actions::DesktopAction),
    ListModels {
        job: Instant,
        cancel: tokio::sync::watch::Receiver<()>,
    },
    LoadGuilds,
    LoadChannels {
        guild_id: String,
    },
    LoadHistory {
        channel_id: String,
    },
    SendMessage {
        channel_id: String,
        content: String,
    },
    SummarizeChannel {
        channel_id: String,
        channel_name: String,
        messages: Vec<MessageRow>,
        user_name: String,
    },
    GenerateDigest {
        job: Instant,
        request: PreparedDigest,
        cancel: Option<tokio::sync::watch::Receiver<()>>,
    },
    SpeakDigest {
        job: Instant,
        speaker: crate::speech::Speaker,
        text: String,
        cancel: tokio::sync::watch::Receiver<()>,
    },
    FetchAvatar {
        url: String,
    },
}
