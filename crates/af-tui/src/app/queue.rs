use af_core::types::{RepeatMode, Track, TrackId};

/// The play queue. `tracks` keeps the order the queue was built in, `order` is
/// the play order (indices into `tracks`, shuffled when shuffle is on) and `pos`
/// is the current position in `order`. The shuffled order is fixed up front, so
/// skipping back with `p` and forward again with `n` returns to the same track.
#[derive(Default)]
pub(super) struct QueueState {
    tracks: Vec<Track>,
    order:  Vec<usize>,
    pos:    Option<usize>,
}

impl QueueState {
    /// Replace the queue and start at `tracks[start]`, returning that track.
    pub(super) fn set(&mut self, tracks: Vec<Track>, start: usize, shuffle: bool) -> Option<Track> {
        if start >= tracks.len() { return None; }
        self.tracks = tracks;
        self.order  = (0..self.tracks.len()).collect();
        self.pos    = Some(start);
        if shuffle { self.shuffle_after_current(); }
        self.current_track().cloned()
    }

    /// Rebuild a saved queue. `order` must be a permutation of `tracks`.
    pub(super) fn restore(&mut self, tracks: Vec<Track>, order: Vec<usize>, pos: Option<usize>) {
        self.tracks = tracks;
        self.order  = order;
        self.pos    = pos.filter(|&p| p < self.order.len());
    }

    /// Track IDs in build order, the play order, and the position.
    pub(super) fn snapshot(&self) -> (Vec<TrackId>, Vec<usize>, Option<usize>) {
        (self.tracks.iter().map(|t| t.id.clone()).collect(), self.order.clone(), self.pos)
    }

    pub(super) fn current_track(&self) -> Option<&Track> {
        self.pos.map(|p| &self.tracks[self.order[p]])
    }

    pub(super) fn pos(&self) -> Option<usize> {
        self.pos
    }

    pub(super) fn len(&self) -> usize {
        self.order.len()
    }

    /// All tracks in play order.
    pub(super) fn iter(&self) -> impl Iterator<Item = &Track> {
        self.order.iter().map(|&i| &self.tracks[i])
    }

    pub(super) fn tracks_mut(&mut self) -> impl Iterator<Item = &mut Track> {
        self.tracks.iter_mut()
    }

    /// Turning shuffle on keeps the current track and shuffles every other track
    /// after it; turning it off resumes the original order from the current track.
    pub(super) fn set_shuffle(&mut self, shuffle: bool) {
        let Some(pos) = self.pos else { return };
        if shuffle {
            self.shuffle_after_current();
        } else {
            let current = self.order[pos];
            self.order  = (0..self.tracks.len()).collect();
            self.pos    = Some(current);
        }
    }

    fn shuffle_after_current(&mut self) {
        let Some(pos) = self.pos else { return };
        let current = self.order[pos];
        let mut rest: Vec<usize> = (0..self.tracks.len()).filter(|&i| i != current).collect();
        fastrand::shuffle(&mut rest);
        self.order = std::iter::once(current).chain(rest).collect();
        self.pos   = Some(0);
    }

    fn next_pos(&self, repeat: RepeatMode, manual: bool) -> Option<usize> {
        let pos = self.pos?;
        match repeat {
            RepeatMode::One if !manual     => Some(pos),
            _ if pos + 1 < self.order.len() => Some(pos + 1),
            RepeatMode::Off                 => None,
            _                               => Some(0),
        }
    }

    /// Step forward in play order. Repeat-one replays only when a track ends on
    /// its own; a manual skip moves on and wraps like repeat-all.
    pub(super) fn advance(&mut self, repeat: RepeatMode, manual: bool) -> Option<Track> {
        self.pos = self.next_pos(repeat, manual);
        self.current_track().cloned()
    }

    /// The track that plays when the current one ends on its own.
    pub(super) fn peek_next(&self, repeat: RepeatMode) -> Option<&Track> {
        self.next_pos(repeat, false).map(|p| &self.tracks[self.order[p]])
    }

    /// Step back in play order; `None` (position unchanged) at the start.
    pub(super) fn go_prev(&mut self) -> Option<Track> {
        let prev = self.pos?.checked_sub(1)?;
        self.pos = Some(prev);
        self.current_track().cloned()
    }

    /// Make play-order position `pos` current.
    pub(super) fn jump(&mut self, pos: usize) -> Option<Track> {
        if pos >= self.order.len() { return None; }
        self.pos = Some(pos);
        self.current_track().cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: &str) -> Track {
        Track {
            id: TrackId(id.into()), title: id.into(), sort_title: None,
            album_id: None, album_title: None, artist_id: None, artist_name: None,
            disc_number: None, track_number: None, duration_secs: None, bitrate: None,
            format: None, cover_art_id: None, has_lyrics: false, play_count: 0,
            last_played_at: None, is_favorite: false,
        }
    }

    fn queue(n: usize, start: usize, shuffle: bool) -> QueueState {
        let mut q = QueueState::default();
        q.set((0..n).map(|i| track(&i.to_string())).collect(), start, shuffle);
        q
    }

    fn id(t: Option<Track>) -> String {
        t.expect("track").id.0
    }

    fn current(q: &QueueState) -> String {
        q.current_track().expect("current").id.0.clone()
    }

    #[test]
    fn linear_next_and_prev() {
        let mut q = queue(3, 0, false);
        assert_eq!(id(q.advance(RepeatMode::Off, true)), "1");
        assert_eq!(id(q.go_prev()), "0");
        assert!(q.go_prev().is_none());
        assert_eq!(current(&q), "0");
    }

    #[test]
    fn shuffle_starts_at_selected_and_covers_every_track() {
        let q = queue(50, 7, true);
        assert_eq!(current(&q), "7");
        let mut ids: Vec<usize> = q.iter().map(|t| t.id.0.parse().unwrap()).collect();
        ids.sort();
        assert_eq!(ids, (0..50).collect::<Vec<_>>());
    }

    #[test]
    fn shuffle_next_after_prev_returns_to_same_track() {
        let mut q = queue(50, 0, true);
        let a = current(&q);
        let b = id(q.advance(RepeatMode::Off, true));
        let c = id(q.advance(RepeatMode::Off, true));
        assert_eq!(id(q.go_prev()), b);
        assert_eq!(id(q.go_prev()), a);
        assert_eq!(id(q.advance(RepeatMode::Off, true)), b);
        assert_eq!(id(q.advance(RepeatMode::Off, true)), c);
    }

    #[test]
    fn turning_shuffle_off_resumes_original_order() {
        let mut q = queue(50, 0, true);
        q.advance(RepeatMode::Off, true);
        let now: usize = current(&q).parse().unwrap();
        q.set_shuffle(false);
        assert_eq!(current(&q), now.to_string());
        if now + 1 < 50 {
            assert_eq!(id(q.advance(RepeatMode::Off, true)), (now + 1).to_string());
        }
    }

    #[test]
    fn repeat_one_replays_only_when_not_skipped() {
        let mut q = queue(3, 0, false);
        assert_eq!(id(q.advance(RepeatMode::One, false)), "0");
        assert_eq!(id(q.advance(RepeatMode::One, true)), "1");
    }

    #[test]
    fn end_of_queue_stops_or_wraps() {
        let mut q = queue(2, 1, false);
        assert_eq!(id(q.advance(RepeatMode::All, false)), "0");
        let mut q = queue(2, 1, false);
        assert!(q.advance(RepeatMode::Off, false).is_none());
        assert!(q.current_track().is_none());
    }

    #[test]
    fn peek_next_matches_automatic_advance() {
        for repeat in [RepeatMode::Off, RepeatMode::All, RepeatMode::One] {
            for start in 0..3 {
                let mut q = queue(3, start, true);
                let peeked = q.peek_next(repeat).map(|t| t.id.0.clone());
                let advanced = q.advance(repeat, false).map(|t| t.id.0);
                assert_eq!(peeked, advanced, "{repeat:?} from {start}");
            }
        }
    }

    #[test]
    fn jump_and_snapshot_restore() {
        let mut q = queue(5, 0, true);
        assert_eq!(q.jump(3).map(|t| t.id), q.iter().nth(3).map(|t| t.id.clone()));
        assert!(q.jump(5).is_none());

        let (ids, order, pos) = q.snapshot();
        let mut restored = QueueState::default();
        restored.restore(ids.iter().map(|i| track(&i.0)).collect(), order, pos);
        assert_eq!(restored.current_track().map(|t| &t.id), q.current_track().map(|t| &t.id));
        assert!(restored.iter().map(|t| &t.id).eq(q.iter().map(|t| &t.id)));
    }
}
