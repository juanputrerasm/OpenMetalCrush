//! Teams for the extension modes (Hockey, Soccer, Race & Rumble), ported from OpenMTM2
//! `src/game/extensions/teams.js`. A team is a number from 0; its name and colour come from these tables.

use super::TeamPicker;

pub const TEAM_NAMES: [&str; 4] = ["Red", "Blue", "Green", "Yellow"];
/// The teams' colours, for the labels over the trucks, the map and the goal frames.
pub const TEAM_COLOURS: [&str; 4] = ["#ff4436", "#3f8cff", "#3fd16a", "#ffd23f"];

/// Two team colours to choose from, no roles (`TWO_TEAM_PICKER`).
pub const TWO_TEAM_PICKER: TeamPicker = TeamPicker { teams: 2, team_names: &TEAM_NAMES, team_colours: &TEAM_COLOURS, roles: None, role_colours: None };

/// Two teams of `count` trucks, the player's (truck 0) first: team 0 or 1 by `random`, then the others alternate, the
/// other team first, so the sizes differ by at most one (`twoTeams`).
pub fn two_teams(count: usize, random: &mut dyn FnMut() -> f64) -> Vec<u32> {
    let mine = if random() < 0.5 { 0 } else { 1 };
    (0..count as u32).map(|i| (mine + i) % 2).collect()
}

/// Teams of `size` trucks in entry order, at most `max` teams (the trucks past them join the last): each truck's team
/// and its place in it (`teamsOf`).
pub fn teams_of(count: usize, size: usize, max: usize) -> (Vec<u32>, Vec<u32>) {
    let (mut teams, mut slots) = (Vec::new(), Vec::new());
    for i in 0..count {
        let team = (max - 1).min(i / size) as u32;
        teams.push(team);
        slots.push(teams.iter().filter(|&&t| t == team).count() as u32 - 1);
    }
    (teams, slots)
}

/// Teams from the Computer Opponents dialog (`pickedTeams`): `picks[i]` the team truck i was given (below
/// `team_count`) or none. A truck with none joins the smallest team so far (the lowest of those tied); without any pick
/// at all, two teams are `two_teams`' random split.
pub fn picked_teams(count: usize, picks: &[Option<u32>], team_count: u32, random: &mut dyn FnMut() -> f64) -> Vec<u32> {
    let given = |i: usize| picks.get(i).copied().flatten().filter(|&t| t < team_count);
    if team_count == 2 && (0..count).all(|i| given(i).is_none()) {
        return two_teams(count, random);
    }
    let mut teams: Vec<Option<u32>> = (0..count).map(given).collect();
    let mut sizes = vec![0u32; team_count as usize];
    for t in teams.iter().flatten() {
        sizes[*t as usize] += 1;
    }
    for t in teams.iter_mut() {
        if t.is_some() {
            continue;
        }
        let least = *sizes.iter().min().unwrap_or(&0);
        let team = sizes.iter().position(|&s| s == least).unwrap_or(0);
        *t = Some(team as u32);
        sizes[team] += 1;
    }
    teams.into_iter().map(|t| t.unwrap_or(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/party-modes.test.mjs "teams: two sides alternate from the player's; fixed teams in entry order"
    #[test]
    fn two_sides_alternate_and_fixed_teams_in_entry_order() {
        assert_eq!(two_teams(5, &mut || 0.2), vec![0, 1, 0, 1, 0]);
        assert_eq!(teams_of(9, 2, 4), (vec![0, 0, 1, 1, 2, 2, 3, 3, 3], vec![0, 1, 0, 1, 0, 1, 0, 1, 2]));
    }
}
