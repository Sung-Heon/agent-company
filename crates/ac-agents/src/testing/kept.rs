pub(crate) fn kept_text(message: &str) -> String {
    let (_, name) = message
        .split_once("raw output stays on this host as ")
        .expect(message);
    let name = name.split_inclusive(".log").next().unwrap();
    std::fs::read_to_string(ac_agents::host_output::directory().join(name)).unwrap()
}
