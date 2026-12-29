use super::{
    Result, cron, cron_recovery, enter::enter, help::HELP, machines, pass::pass, pi_setup,
    rotation, seat, shortcut, start::start, sweep, this_machine::base,
};
use std::path::Path;

pub fn run(args: &[&str], landing: seat::LandingLoad, seat_view: seat::SeatView) -> Result<()> {
    let standing = match args {
        ["list"] => rotation::inventory(),
        ["install-pi"] => pi_setup::install()?,
        ["shortcut", host, cwd, session, intent @ ("queue" | "steer")] => {
            shortcut::run(host, cwd, session, intent)?
        }
        ["start", store, endpoint, key, name, task, agent, target] => start(
            Path::new(store),
            endpoint,
            [key, name, task, agent, target],
            landing,
        )?,
        ["start", store, endpoint, key, name, task, target] => start(
            Path::new(store),
            endpoint,
            [key, name, task, "", target],
            landing,
        )?,
        ["pass", store, endpoint, key, name] => {
            sweep::sweep_ended(endpoint, Path::new(key), Path::new(store));
            pass(Path::new(store), endpoint, key, name)?
        }
        ["cron", state, endpoint, key, repository, clis @ ..] if clis.len() <= 1 => {
            let named: Vec<_> = clis.first().map_or_else(
                || {
                    ac_agents::worker::TURNS
                        .iter()
                        .map(|turn| turn.name)
                        .collect()
                },
                |list| list.split(',').collect(),
            );
            let limits = cron::Limits {
                wall: std::time::Duration::from_secs(4 * 3600),
                stall: std::time::Duration::from_secs(1800),
            };
            cron::tick(
                Path::new(state),
                endpoint,
                Path::new(key),
                Path::new(repository),
                &named,
                &limits,
            )?
        }
        ["cron-supervise", group, args @ ..] if !args.is_empty() => {
            return cron_recovery::supervise(Path::new(group), args);
        }
        ["enter", name] => return enter(name),
        ["pull", store, endpoint, "--host", host]
        | ["pull", store, endpoint, _, "--host", host] => {
            machines::host::serve(Path::new(store), endpoint, host, landing, seat_view)?
        }
        ["peer", store, endpoint, target, "--", command @ ..] if !command.is_empty() => {
            machines::peer::tick(Path::new(store), endpoint, target, command)?
        }
        ["survey"] => serde_json::to_value(machines::reported(&base()?)?)?,
        ["server-source"] => serde_json::to_value(machines::server_source(base().ok().as_deref()))?,
        ["peer-source", store, host] => {
            let mut input = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut input)?;
            serde_json::to_value(machines::peer_source(Path::new(store), host, &input)?)?
        }
        ["--help" | "-h"] => {
            println!("{HELP}");
            return Ok(());
        }
        _ => return Err(HELP.into()),
    };
    println!("{}", serde_json::to_string_pretty(&standing)?);
    match standing["act"] == "look" {
        true => Err(standing["says"].as_str().unwrap_or_default().into()),
        false => Ok(()),
    }
}
