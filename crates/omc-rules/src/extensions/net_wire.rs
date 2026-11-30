//! Extension state over the network, ported from OpenMTM2 `src/game/extensions/net-wire.js` (docs/EXTENSIONS.md,
//! "Over the network"): each machine numbers its trucks itself (its own player is truck 0), so per-truck values travel
//! keyed by vehicle number and are put back in local order on arrival. The states are JSON, as the room carries them.

use serde_json::{Map, Value};

/// A per-truck array as `{ vehicle: value }` (`byVehicle`).
pub fn by_vehicle(values: &[Value], vehicle_of: &dyn Fn(usize) -> u32) -> Value {
    Value::Object(values.iter().enumerate().map(|(i, v)| (vehicle_of(i).to_string(), v.clone())).collect::<Map<_, _>>())
}

/// `{ vehicle: value }` back as a per-truck array of `count`, `fill` for trucks not given (`fromVehicles`).
pub fn from_vehicles(obj: Option<&Value>, local_of: &dyn Fn(u32) -> Option<usize>, count: usize, fill: Value) -> Vec<Value> {
    let mut out = vec![fill; count];
    if let Some(Value::Object(m)) = obj {
        for (vehicle, v) in m {
            let Ok(vehicle) = vehicle.parse::<f64>() else { continue };
            if vehicle < 0.0 || vehicle.fract() != 0.0 {
                continue;
            }
            if let Some(i) = local_of(vehicle as u32).filter(|&i| i < count) {
                out[i] = v.clone();
            }
        }
    }
    out
}

/// A truck index as a vehicle number, 0 for none (`vehicleIndex`).
pub fn vehicle_index(i: i64, vehicle_of: &dyn Fn(usize) -> u32) -> u32 {
    if i >= 0 {
        vehicle_of(i as usize)
    } else {
        0
    }
}

/// A vehicle number as a local truck index, -1 for none (`localIndex`).
pub fn local_index(vehicle: u32, local_of: &dyn Fn(u32) -> Option<usize>) -> i64 {
    if vehicle == 0 {
        return -1;
    }
    local_of(vehicle).map_or(-1, |i| i as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn per_truck_values_go_by_vehicle_and_come_back_in_local_order() {
        let vof = |i: usize| i as u32 + 1;
        let lof = |v: u32| v.checked_sub(1).map(|i| i as usize);
        let wire = by_vehicle(&[json!(4), json!(5), json!(6)], &vof);
        assert_eq!(wire, json!({ "1": 4, "2": 5, "3": 6 }));
        // Another machine whose own player is vehicle 2: its truck 0.
        let other = |v: u32| [1usize, 0, 2].get(v as usize - 1).copied();
        assert_eq!(from_vehicles(Some(&wire), &other, 3, json!(0)), vec![json!(5), json!(4), json!(6)]);
        assert_eq!(from_vehicles(Some(&wire), &lof, 2, json!(0)), vec![json!(4), json!(5)]);
        assert_eq!(vehicle_index(-1, &vof), 0);
        assert_eq!(local_index(0, &lof), -1);
        assert_eq!(local_index(3, &lof), 2);
    }
}
