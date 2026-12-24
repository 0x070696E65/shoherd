//! 終わったことに、利用者がまだ気づいていないセッション。
//!
//! 守る条件は specs/Attention.tla に書いてある。

use std::collections::HashMap;

use crate::session::{Millis, Session};

/// 元のツールの記録は少し遅れて届く。その間は、見ているかもしれないので印を見せない。
const VISIT_DELAY: Millis = 10_000;

/// 利用者が、その結果を元のツールで見たか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Seen,
    /// ツールは手前にあるが、そのセッションを見たかはまだ分からない
    Maybe,
    No,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Mark {
    finished_at: Millis,
    marked_at: Millis,
    is_hidden: bool,
}

#[derive(Debug, Default)]
pub struct Attention {
    marks: HashMap<String, Mark>,
    /// メニューを開いたときにあった印。開いている間に増えたものは、閉じても消さない
    shown: HashMap<String, Millis>,
}

impl Attention {
    pub fn is_empty(&self) -> bool {
        self.marks.is_empty()
    }

    pub fn mark(&mut self, id: &str, finished_at: Millis, now: Millis) {
        let mark = Mark {
            finished_at,
            marked_at: now,
            is_hidden: false,
        };
        self.marks.insert(id.to_owned(), mark);
    }

    /// 見終わったもの、次の処理が始まったもの、一覧から消えたものの印を外す。
    pub fn update(&mut self, sessions: &[Session], look: impl Fn(&Session) -> Look, now: Millis) {
        self.marks.retain(|id, mark| {
            let session = sessions.iter().find(|session| session.id == *id);
            let Some(session) = session.filter(|session| {
                !session.excluded && session.finished_at == Some(mark.finished_at)
            }) else {
                return false;
            };
            let look = look(session);
            mark.is_hidden = look == Look::Maybe && now - mark.marked_at < VISIT_DELAY;
            look != Look::Seen
        });
    }

    pub fn is_marked(&self, id: &str) -> bool {
        self.marks.contains_key(id)
    }

    /// 印を見せるセッションか。
    pub fn contains(&self, id: &str) -> bool {
        self.marks.get(id).is_some_and(|mark| !mark.is_hidden)
    }

    /// 一覧を見せ始めた。
    pub fn open(&mut self) {
        let marks = self.marks.iter();
        self.shown = marks
            .map(|(id, mark)| (id.clone(), mark.finished_at))
            .collect();
    }

    /// 一覧を見終わった。見せたものだけ印を外す。
    pub fn close(&mut self) {
        let shown = std::mem::take(&mut self.shown);
        self.marks
            .retain(|id, mark| shown.get(id) != Some(&mark.finished_at));
    }
}
