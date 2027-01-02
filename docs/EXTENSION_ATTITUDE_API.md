# Extension API 2: stock-MTM attitude assists

API 2 adds the optional `attitudeAssist(truck, game)` mutator hook and
the global `actionKey` setting of type `key`. API 1 manifests remain
supported. The existing hook indices and shared block offsets are unchanged.

The new hook runs before the stock MTM integrator for the local human
player in MTM1, MTM2, OMTM2 and CP4. It is excluded in network races,
AI, remote trucks, EVO/CPR vehicles, helicopter recovery, unrecognized
physics rules, and whenever a replacement driveline is present.

The script receives the usual read-only prior-step vehicle inputs and
settings, plus:

- `truck.centerOfGravity` and `truck.wheels[i].y` give body-space CG coordinates and hub heights in feet.
- `truck.pitch`: radians, positive nose up.
- `truck.roll`: radians (MTM body convention).
- `truck.upright`: vertical cosine of the body up axis.
- `truck.rates`: roll, pitch, yaw rates (positive pitch rate is nose down).
- `truck.hullContact`: hull scrape proximity/contact.
- `truck.attitudeInput.key`: held chosen physical action key.
- `truck.attitudeInput.stickX/stickY`: raw left-stick directions, right/down
  positive, with deadzone. `keyX/keyY` are the assigned drive keys, same axes.
- `truck.angularAcceleration`: zeroed array [roll, pitch, yaw] in rad/s².
  Only these three output components may change simulation state in
  this stage. The host validates finite results and clamps to ±8, ±13,
  ±8 respectively, scales by body inertia, then lets stock physics
  integrate the resulting moment. No direct pose or drivetrain write.

Example key declaration:
```json
{"key":"actionKey","label":"Assist key","type":"key","default":"Space"}
```
The extension's default is unassigned if the key is already bound to
another base action. Selecting a conflicting key explicitly opens a
confirmation; choosing to share it does not change the original binding.
The new stage is intentionally not a simulation-model feature.

## Extension distribution and testing

Distribute an imported extension POD independently of the game repository.
A compatible extension may be imported through Options > Extensions; the
host provides the hooks and controls but ships no attitude-assist extension.
The generic host integration tests use a minimal inline script to exercise
API-version gating and replacement-driveline isolation. Extension-specific
behavior and packaging tests belong with the separately distributed POD.

See [extension menu controls](EXTENSION-MENU-API.md) for presentation hints.
