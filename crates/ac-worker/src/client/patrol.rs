thread_local!(static PATROL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

pub fn patrol() {
    PATROL.set(true);
}

pub(crate) fn origin() -> &'static str {
    if PATROL.get() { "patrol" } else { "" }
}
