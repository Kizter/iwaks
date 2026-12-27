//! When the mini player opens and closes by itself.

/// What to do with the mini player after the main window changed.
#[derive(Debug, PartialEq, Eq)]
pub enum MiniAction {
    Open,
    Close,
    Keep,
}

/// `automatic`: the open one appeared because the main window was minimized.
/// One the user opened stays until the user closes it.
pub fn next(minimized: bool, open: bool, automatic: bool) -> MiniAction {
    match (minimized, open) {
        (true, false) => MiniAction::Open,
        (false, true) if automatic => MiniAction::Close,
        _ => MiniAction::Keep,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_automatic_mini_player_closes_by_itself() {
        assert_eq!(next(true, false, false), MiniAction::Open);
        assert_eq!(next(true, true, false), MiniAction::Keep);
        assert_eq!(next(false, true, true), MiniAction::Close);
        assert_eq!(next(false, true, false), MiniAction::Keep, "opened by hand");
        assert_eq!(next(false, false, false), MiniAction::Keep);
    }
}
