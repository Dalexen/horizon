//! A running server given another view and simulation distance (`config set`, the management
//! protocol, a mod): the players a region holds are told, and follow it as the server's own do.
use super::*;

/// What the player was told since the last look: each chunk radius, then each simulation distance.
fn told(rx: &std::sync::mpsc::Receiver<crate::lan::Out>) -> (Vec<i32>, Vec<i32>) {
    let (mut radius, mut simulation) = (Vec::new(), Vec::new());
    for packet in sent(rx) {
        match packet {
            C::SetChunkCacheRadius(p) => radius.push(p.distance),
            C::SetSimulationDistance(p) => simulation.push(p.distance),
            _ => {}
        }
    }
    (radius, simulation)
}

#[test]
fn a_regions_players_follow_the_servers_changed_distances() {
    let (mut server, rx) = hub_with_a_guest();
    server.guests.update(0, |g| g.info.view_distance = 8);
    server.set_view_distance(4);
    server.set_simulation_distance(4);
    let mut region = server.region_shell();
    region.guests.extend(server.lend_guest(1));
    while rx.try_recv().is_ok() {}
    server.set_view_distance(10);
    server.set_simulation_distance(6);
    assert_eq!(told(&rx), (vec![], vec![]), "the region holds the player");
    region.copy_region_settings(&server);
    assert_eq!(told(&rx), (vec![10], vec![6]));
    // As far as the player's client asked for, below what the server allows.
    assert_eq!(region.guests[0].view_distance, 8);
    // The region reads the settings every tick: the same ones again tell the player nothing.
    region.copy_region_settings(&server);
    assert_eq!(told(&rx), (vec![], vec![]));
}
