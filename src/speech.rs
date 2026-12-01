use std::fmt::Write as _;
use std::process::Stdio;
use std::time::Duration;

use serde::Deserialize;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::watch;

use crate::digest::{ChannelActivity, DigestReport};
use crate::model::MessageRow;

const WORD_LIMIT: usize = 90;
const POINT_LIMIT: usize = 3;

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Speaker {
    #[default]
    Say,
    VoiceSay,
}

#[derive(Debug, Clone)]
pub struct SpokenBrief {
    lead: String,
    points: Vec<SpokenPoint>,
    note: &'static str,
}

#[derive(Debug, Clone)]
struct SpokenPoint {
    channel_id: String,
    message_id: String,
    text: String,
}

impl SpokenBrief {
    pub fn from_history(
        scope: &str,
        activities: &[ChannelActivity],
        report: &DigestReport,
        incomplete: bool,
    ) -> Self {
        let scope = excerpt(scope, 12);
        let total: usize = activities
            .iter()
            .map(|activity| activity.messages.len())
            .sum();
        let mut brief = Self {
            lead: format!("{scope}, {}.", report.window.replace("24h", "24 hours")),
            points: Vec::new(),
            note: if incomplete {
                "Some history is incomplete or unavailable."
            } else if total == 0 {
                "No activity in this window."
            } else {
                ""
            },
        };

        for item in report
            .needs_you
            .iter()
            .filter(|item| !item.mention)
            .chain(report.needs_you.iter().filter(|item| item.mention))
        {
            let source = activities
                .iter()
                .find(|activity| activity.candidate.channel.id == item.channel_id)
                .and_then(|activity| {
                    activity
                        .messages
                        .iter()
                        .find(|message| message.id == item.message_id)
                });
            if let Some(message) = source {
                let label = if item.mention { "Mention" } else { "For you" };
                brief.push(label, message, &message.content);
            }
            if brief.points.len() == POINT_LIMIT {
                return brief;
            }
        }

        for (labels, kind) in [
            (&["next step", "action", "to do"][..], "Next step"),
            (&["decision", "decided", "agreed"][..], "Decision"),
        ] {
            for message in activities
                .iter()
                .flat_map(|activity| activity.messages.iter().rev())
            {
                let body = message.content.lines().find_map(|line| {
                    let line = line.trim_start_matches([' ', '\t', '*', '#', '-', '>']);
                    if let Some((prefix, body)) = line.split_once(':')
                        && labels
                            .iter()
                            .any(|label| prefix.trim().eq_ignore_ascii_case(label))
                    {
                        return Some(body.trim_start_matches('*'));
                    }
                    if kind == "Decision" {
                        return ["we decided to ", "we agreed to "].into_iter().find_map(
                            |prefix| {
                                line.get(..prefix.len())
                                    .filter(|head| head.eq_ignore_ascii_case(prefix))
                                    .and_then(|_| line.get(prefix.len()..))
                            },
                        );
                    }
                    None
                });
                if let Some(body) = body {
                    brief.push(kind, message, body);
                }
                if brief.points.len() == POINT_LIMIT {
                    return brief;
                }
            }
        }
        if brief.points.is_empty() {
            let latest = activities
                .iter()
                .flat_map(|activity| activity.messages.iter())
                .filter(|message| !message.content.trim().is_empty())
                .max_by_key(|message| crate::digest::snowflake_timestamp_ms(&message.id));
            if let Some(message) = latest {
                brief.push("Update", message, &message.content);
            }
        }
        if brief.points.is_empty() && total != 0 {
            let messages = crate::digest::plural(total, "message");
            let _ = write!(brief.lead, " {messages}. See the digest for details.");
        }
        brief
    }

    fn push(&mut self, label: &str, message: &MessageRow, body: &str) {
        if self
            .points
            .iter()
            .any(|point| point.channel_id == message.channel_id && point.message_id == message.id)
        {
            return;
        }
        let body = excerpt(body, 19);
        if !body.is_empty() {
            let punctuation = if body.ends_with(['.', '?', '!']) {
                ""
            } else {
                "."
            };
            self.points.push(SpokenPoint {
                channel_id: message.channel_id.clone(),
                message_id: message.id.clone(),
                text: format!("{label}: {body}{punctuation}"),
            });
        }
    }

    pub fn script(&self) -> String {
        self.lead
            .split_whitespace()
            .chain(
                self.points
                    .iter()
                    .flat_map(|point| point.text.split_whitespace()),
            )
            .chain(self.note.split_whitespace())
            .take(WORD_LIMIT)
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub(crate) fn display_lines(&self) -> impl Iterator<Item = &str> {
        self.points
            .iter()
            .map(|point| point.text.as_str())
            .chain((!self.note.is_empty()).then_some(self.note))
    }

    #[cfg(test)]
    pub fn sources(&self) -> impl Iterator<Item = (&str, &str)> {
        self.points
            .iter()
            .map(|point| (point.channel_id.as_str(), point.message_id.as_str()))
    }
}

fn excerpt(text: &str, words: usize) -> String {
    text.split_whitespace()
        .filter_map(|word| {
            let word = word.trim_matches(['*', '`', '_', '~', '#', '>', '<', '|']);
            (!word.is_empty()
                && !word.contains("://")
                && !word.starts_with("@&")
                && !is_custom_emoji(word))
            .then_some(word)
        })
        .take(words)
        .map(|word| {
            word.chars()
                .filter(|ch| !ch.is_control())
                .take(48)
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_custom_emoji(word: &str) -> bool {
    word.strip_prefix(':')
        .or_else(|| word.strip_prefix("a:"))
        .and_then(|part| part.split_once(':'))
        .is_some_and(|(name, id)| {
            !name.is_empty() && !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())
        })
}

impl Speaker {
    pub async fn speak(
        self,
        text: &str,
        cancelled: watch::Receiver<()>,
    ) -> Result<(), &'static str> {
        let mut command = match self {
            Self::Say => Command::new("/usr/bin/say"),
            Self::VoiceSay => Command::new("voice-say"),
        };
        match self {
            Self::Say => command.args(["-f", "-"]),
            Self::VoiceSay => command.args(["--no-controls", "--wait"]),
        };
        run_command(command, text, cancelled).await
    }
}

pub(crate) async fn run_command(
    mut command: Command,
    text: &str,
    mut cancelled: watch::Receiver<()>,
) -> Result<(), &'static str> {
    tokio::select! {
        biased;
        _ = cancelled.changed() => Ok(()),
        result = tokio::time::timeout(Duration::from_secs(120), async {
            let mut child = command.stdin(Stdio::piped())
                .stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true)
                .spawn().map_err(|_| "Could not start the digest speaker")?;
            let mut input = child.stdin.take().ok_or("Could not open speaker input")?;
            input.write_all(text.as_bytes()).await.map_err(|_| "Could not send the brief to the speaker")?;
            drop(input);
            let status = child.wait().await.map_err(|_| "Could not wait for the speaker")?;
            if status.success() { Ok(()) } else { Err("Digest speaker failed") }
        }) => result.unwrap_or(Err("Digest speech timed out")),
    }
}
