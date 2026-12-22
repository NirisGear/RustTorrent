use librqbit::ListOnlyResponse;

pub(crate) enum Event {
    Listed(Result<ListOnlyResponse, String>),
    Added(Result<(usize, bool), String>),
    Trackers(Result<Vec<String>, String>),
    TrackersApplied(Vec<String>),
    Verified(usize, Result<(usize, usize), String>),
}