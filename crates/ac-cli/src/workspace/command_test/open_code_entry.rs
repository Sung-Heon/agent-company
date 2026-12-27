use super::*;
use crate::seat_discovery::{assert_login_refused, set_go_key};
use std::time::Duration;

const ACCOUNT: &str = "go:1a40d318853e04e906f7";

use crate::fixture::now;

fn feed(id: &str) -> Value {
    json!({"accounts":[{"id":id,"provider":"go","updated_at":now(),"windows":go_windows()}]})
}

fn fresh_through(last_fresh_ms: u64) -> Value {
    let mut reply = feed(ACCOUNT);
    reply["accounts"][0]["updated_at"] = json!(last_fresh_ms - 1_200_000);
    reply
}

// The old account still has credit when the login changes during the quota request.
pub(crate) fn swap_during_read(root: &Path, home: &Path, stand: &Overlord, name: &str) {
    let login = home.join(".local/share/opencode/opencode.db");
    let changing = login.clone();
    stand.quota_feed(move || {
        set_go_key(&changing, "another");
        Some(feed(ACCOUNT))
    });
    assert_login_refused(root, name);
    set_go_key(&login, "account-private");
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Case {
    Down,
    Lost,
    Expire,
}

impl Case {
    pub(crate) fn select(self, stand: &Overlord) {
        match self {
            Self::Down => stand.quota_feed(|| None),
            // A reading with ten seconds left must still qualify for listing.
            Self::Expire => stand.quota_feed(|| Some(fresh_through(now() + 10_000))),
            Self::Lost => stand.quotas(feed(ACCOUNT)),
        }
    }

    pub(crate) fn before_entry(self, root: &Path, stand: &Overlord, record: &Value) {
        let listed = !matches!(self, Self::Down);
        assert_eq!(record["go_fallback"], listed, "{self:?}");
        match self {
            Self::Lost => stand.quota_feed(|| None),
            Self::Expire => stand.quota_feed(|| {
                let deadline_ms = now() + 1000;
                let reply = fresh_through(deadline_ms);
                std::thread::sleep(Duration::from_millis(deadline_ms.saturating_sub(now()) + 1));
                Some(reply)
            }),
            // A recovery cannot enable a Go model omitted from the original listing check.
            Self::Down => stand.quotas(feed(ACCOUNT)),
        }
        fs::write(root.join("free-only"), "").unwrap();
    }
}

#[test]
fn a_balance_lost_after_the_start_keeps_the_entry_free() {
    pickup_through(
        "opencode",
        |_, stand| Case::Lost.select(stand),
        |root, stand, record| Case::Lost.before_entry(root, stand, record),
    );
}
