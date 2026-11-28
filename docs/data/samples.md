# Stored samples

`fetch` writes one directory per run:

```
samples/
  20261121-234500/
    meta.json            run metadata (device name, intent, since/until)
    capabilities.json    or device.json, activity.json, … one file per requested area
    raw/
      sequence_data.bin
      rrisqi_data.bin
      ecg_analysis_data.bin
      42_gps.bin
      42_pdr.bin
      sleep_state.bin
      sleep_data.bin
```

- The root is `--out` (default `samples`), which is in `.gitignore`. Do not commit it: health
  values plus the device name and serial are personal.
- Raw files are exactly what the watch sent, so they can be re-parsed after a parser fix:
  `HuaweiFileParsers` calls are pure functions of the bytes.
- JSON files are pretty-printed with sorted keys so diffs between runs are readable.
- `meta.json` contains the device name, the time window and `connectionsPerArea`, not the
  Bluetooth address, account ID or keys.
- The terminal summary (without `--json`) prints only counts and flags, so a shared terminal
  log does not leak values.

## Reading a sample back

```sh
python3 - <<'EOF'
import json, glob
for path in glob.glob('samples/*/workouts.json'):
    data = json.load(open(path))
    for workout in data.get('workouts', []):
        s = workout.get('summary', {})
        print(s.get('startISO'), s.get('typeName'), s.get('distanceMeters'), s.get('vo2MaxMlKgMin'))
EOF
```

## Tests

Offline tests never read `samples/`. They build synthetic payloads from the layouts in these
docs: step bitmaps, sleep containers, sequence files, stress entries, GPS deltas, workout totals
and a canned file-transfer channel (`crates/huabridge-proto/tests/`, plus the
`fixtures/sim` conformance suite).
