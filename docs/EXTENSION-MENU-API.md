# Generic extension settings UI, API 2 additions

Presentation hints change the host's editor, not the typed value or
the extension's physics. The optional `presentation` key is ignored by
older hosts. Existing manifests and values remain compatible.

The current menu toolkit supports:

| Manifest type | Supported presentation |
| --- | --- |
| boolean | Checkbox/toggle |
| number | Numeric drag field (default), slider |
| select | Dropdown/combobox (default), list box, radio-button group |
| key | Configurable physical keyboard key picker, with conflict warning |

Examples:

```json
{
  "key": "angleLimit", "label": "Maximum angle",
  "type": "number", "min": 15, "max": 40, "step": 1,
  "default": 38, "suffix": "°", "presentation": "slider"
}
```

```json
{
  "key": "response", "label": "Response", "type": "select",
  "options": [
    {"value": "smooth", "label": "Smooth"},
    {"value": "fast", "label": "Fast"}
  ],
  "default": "smooth", "presentation": "list"
}
```

Use `"presentation":"radio"` for the same options as a radio group, or
`"presentation":"dropdown"` / `"combobox"` for a dropdown. These all
remain the same validated string. Number settings retain their normal
min/max/step validation and saved values.

New optional read-only attitude geometry: `truck.centerOfGravity`
(body x/y/z in feet) and `truck.wheels[i].y` (hub height in body feet).
The original block offsets are unchanged. A POD can detect absence of
these fields on older API 2 hosts and fall back safely.
