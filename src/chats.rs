//! Yapay zekâ sohbetleri: sorular, yanıtları ve zamanları. Notlar gibi bellekte
//! tutulur; yanıttaki komutlar ayrıca saklanmaz, metinden çıkarılır (bkz. ai.rs).

use std::cmp::Reverse;

use chrono::TimeZone as _;
use serde::{Deserialize, Serialize};

use crate::{
    ai::{self, Part, Turn},
    fuzzy,
    i18n::tr,
};

/// Bir soru ve yanıtı.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Message {
    /// Sorulma zamanı (ms); sohbet içinde kimlik yerine de geçer.
    pub asked: i64,
    pub question: String,
    /// Yanıtın geldiği zaman (ms).
    pub answered: i64,
    /// Boşsa soru yanıtsız kalmıştır.
    pub answer: String,
    /// Yanıtlayan model.
    pub model: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Chat {
    pub id: i64,
    /// Kullanıcının verdiği ad; boşsa ilk soru görünür.
    pub title: String,
    /// Eskiden yeniye.
    pub messages: Vec<Message>,
    /// Son sorunun ya da yanıtın zamanı (ms); düzenlemek değiştirmez.
    pub updated: i64,
}

impl Chat {
    pub fn name(&self) -> &str {
        if !self.title.is_empty() {
            return &self.title;
        }
        let first = self.messages.first().map(|message| &message.question);
        first
            .and_then(|text| text.lines().find(|line| !line.trim().is_empty()))
            .unwrap_or_default()
            .trim()
    }

    pub fn message(&self, asked: i64) -> Option<&Message> {
        self.messages.iter().find(|message| message.asked == asked)
    }

    /// En son yanıtlardaki ilk komut; listede gösterilir.
    pub fn last_command(&self) -> Option<String> {
        self.messages.iter().rev().find_map(|message| {
            ai::parts(&message.answer)
                .into_iter()
                .find_map(|part| match part {
                    Part::Command(command) => Some(command),
                    Part::Text(_) => None,
                })
        })
    }

    /// Bu soru için modele gidecek yazışma: önceki yanıtlanmış sorular ve sorunun kendisi.
    pub fn turns(&self, asked: i64) -> Vec<Turn> {
        let mut turns = Vec::new();
        for message in &self.messages {
            let current = message.asked == asked;
            if !current && message.answer.is_empty() {
                continue;
            }
            turns.push(Turn {
                user: true,
                text: message.question.clone(),
            });
            if current {
                break;
            }
            turns.push(Turn {
                user: false,
                text: message.answer.clone(),
            });
        }
        turns
    }

    /// Ad, soru ve yanıtlarda geçiyorsa `true`; `query` [`fuzzy::fold`] ile çevrilmiştir.
    fn matches(&self, query: &str) -> bool {
        let has = |text: &str| fuzzy::fold(text).contains(query);
        has(&self.title)
            || self
                .messages
                .iter()
                .any(|message| has(&message.question) || has(&message.answer))
    }
}

/// Aramaya uyan sohbetlerin kimlikleri, en son kullanılan önce.
pub fn found(chats: &[Chat], query: &str) -> Vec<i64> {
    let query = fuzzy::fold(query.trim());
    let mut found: Vec<&Chat> = chats
        .iter()
        .filter(|chat| query.is_empty() || chat.matches(&query))
        .collect();
    found.sort_by_key(|chat| (Reverse(chat.updated), Reverse(chat.id)));
    found.into_iter().map(|chat| chat.id).collect()
}

/// Yerel tarih ve saat.
pub fn date(time: i64) -> String {
    chrono::Local
        .timestamp_millis_opt(time)
        .single()
        .map(|time| time.format(tr!("ai.date_format").as_ref()).to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(asked: i64, question: &str, answer: &str) -> Message {
        Message {
            asked,
            question: question.into(),
            answer: answer.into(),
            ..Default::default()
        }
    }

    fn chat(id: i64, updated: i64, messages: Vec<Message>) -> Chat {
        Chat {
            id,
            updated,
            messages,
            ..Default::default()
        }
    }

    #[test]
    fn turns_skip_unanswered_questions_and_stop_at_the_asked_one() {
        let chat = chat(
            1,
            0,
            vec![
                message(1, "a", "A"),
                message(2, "b", ""),
                message(3, "c", ""),
                message(4, "d", "D"),
            ],
        );
        let texts: Vec<(bool, String)> = chat
            .turns(3)
            .into_iter()
            .map(|turn| (turn.user, turn.text))
            .collect();
        assert_eq!(
            texts,
            [(true, "a".into()), (false, "A".into()), (true, "c".into())]
        );
    }

    #[test]
    fn name_and_command_come_from_the_messages() {
        let mut chat = chat(
            1,
            0,
            vec![
                message(1, "\n büyük dosyalar \nnerede", "Şöyle:\n```sh\nls\n```"),
                message(2, "teşekkürler", "Rica ederim."),
            ],
        );
        assert_eq!(chat.name(), "büyük dosyalar");
        assert_eq!(chat.last_command().as_deref(), Some("ls"));
        chat.title = "Disk".into();
        assert_eq!(chat.name(), "Disk");
    }

    #[test]
    fn search_covers_questions_and_answers_newest_first() {
        let chats = [
            chat(1, 10, vec![message(1, "Işık", "x")]),
            chat(2, 30, vec![message(1, "y", "ışık hızı")]),
            chat(3, 20, vec![message(1, "z", "")]),
        ];
        assert_eq!(found(&chats, ""), [2, 3, 1]);
        assert_eq!(found(&chats, " isik "), [2, 1]);
    }
}
