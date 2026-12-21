//! What WeChat gets back from a shared chat or project: the task's status
//! only, its status and filtered answer, or also the changes and files it
//! returns. The levels are ordered from narrowest to widest.

/// One grant's reply level. Files need answers, so there is no level with
/// files but without answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ReplyLevel {
    /// Tasks run; WeChat sees their state, never the answer.
    Status,
    /// The state and the answer, filtered for likely secrets.
    Answer,
    /// Also the code changes and files the task returns.
    AnswerAndFiles,
}

impl ReplyLevel {
    pub const ALL: [ReplyLevel; 3] = [
        ReplyLevel::Status,
        ReplyLevel::Answer,
        ReplyLevel::AnswerAndFiles,
    ];

    /// The level a saved grant has. Results without text replies count as
    /// status only, as the gateway treats them.
    pub fn of(text_replies: bool, results: bool) -> ReplyLevel {
        match (text_replies, results) {
            (false, _) => ReplyLevel::Status,
            (true, false) => ReplyLevel::Answer,
            (true, true) => ReplyLevel::AnswerAndFiles,
        }
    }

    pub fn text_replies(self) -> bool {
        self != ReplyLevel::Status
    }

    pub fn results(self) -> bool {
        self == ReplyLevel::AnswerAndFiles
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_round_trip_and_files_need_answers() {
        for level in ReplyLevel::ALL {
            assert_eq!(ReplyLevel::of(level.text_replies(), level.results()), level);
        }
        assert_eq!(ReplyLevel::of(false, true), ReplyLevel::Status);
        assert!(ReplyLevel::Status < ReplyLevel::Answer);
        assert!(ReplyLevel::Answer < ReplyLevel::AnswerAndFiles);
    }
}
