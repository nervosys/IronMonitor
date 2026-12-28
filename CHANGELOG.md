# Changelog

All notable changes to IronMonitor will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [8.1.0] - 2026-12-27

### Changed

- **HTTPS trusts the certificates the operating system trusts again**, as it did before
  8.0.0, so a private or company CA installed on the machine works for an internal AI
  server or a proxy. Encryption stays on IronCrypto. On Linux this needs the system's
  CA certificates (`ca-certificates` on most distributions), which a minimal container
  may lack. `reqwest` moves to 0.13.
- Dependencies: `toml` 0.9, `chrono` 0.4.46 and `hostname` 0.4.2. `owned_ttf_parser` and
  `pin-project-lite` move off versions their authors have yanked.

## [8.0.0] - 2026-12-27

A major release because two changes can break an existing setup: HTTPS endpoints whose
certificate only the operating system trusts are refused, and the library's public
`telemetry` API changed. Both are described below.

### Added

- A `sensors` domain that reports individual hardware channels, each with its label,
  device, unit and source. Linux reads every channel the kernel's hwmon drivers
  expose. Windows and Linux also read ARCTIC Fan Controller and Aquacomputer D5 Next,
  QUADRO and OCTO controllers over the OS HID interface, read-only. A probe that is
  not connected or a controller that cannot be opened is reported unavailable with
  the reason. The USB readers are tested against constructed reports; none has yet
  been run against a physical controller. `ONTOLOGY_VERSION` is bumped to `1.3`, and
  an `amperes` unit is added.
- `ironmon gui --agent` drives the desktop navigation over JSON Lines on stdin and
  stdout, through the same DeweyGUI widgets the window draws.

### Changed

- The GUI header is drawn with DeweyGUI, and tab labels no longer carry icons. The
  default Cyber theme's sections lose their outline and fill, and the TUI's default
  palette moves to match it.
- `ironmon snapshot --domain <name>` runs only the readers that domain needs. It used
  to run every reader and discard the rest, which could take tens of seconds on a
  busy machine.
- **Registration goes through IronTelemetry** (`irontelemetry` 0.2.0, the
  telemetry client the other NERVOSYS apps use). `ironmon serve` gets its token
  for the `/v1/metrics` push from it, under the same registration, backoff and
  safeguards: a 401 rotates the token (at most once a day) and a 403 stops it for
  a day, where a 403 used to stop it for good. Its state lives in a `telemetry`
  folder beside the consent record. On first use it takes over the existing
  install id, so the install stays one install, and the old `telemetry_token`
  file is deleted (a new token is issued for the same id). An install already
  revoked stays off.
- **IronTelemetry's opt-outs now apply too:** `DO_NOT_TRACK`, `CI`,
  `NERVOSYS_TELEMETRY=0` and an opt-out recorded by another NERVOSYS app stop
  the push before anything is registered. IronMonitor's own consent and
  `--no-telemetry` / `--offline` / `IRONMON_NO_TELEMETRY` are unchanged.
- **Breaking: HTTPS runs on IronCrypto through rustls**, not the operating system's TLS library,
  and offers a post-quantum hybrid key exchange first. Certificates are checked
  against Mozilla's public roots, so one that only the operating system trusts, such
  as a private or company CA on an internal AI server or a proxy, is now refused.
  Plain `http://` endpoints are unaffected. Hashing and random ids use IronCrypto too.
- **Breaking:** `telemetry::ensure_token` takes the refused token and its HTTP status
  instead of a `rotate` flag.

### Removed

- **Breaking:** the `telemetry::REGISTER_URL` constant. IronTelemetry now does the
  registration it was for.

### Fixed

- An inference engine's GPUs were reported `<unmatched>` by `ironmon get`, and by
  `ironmon serve` when no client also asked for the `gpu` domain, because nothing had
  enumerated the GPUs to match against. The first match now enumerates them. Since
  7.5.0.
- A snapshot whose read of agent recordings stopped at its deadline before the first
  file reported `agents.recordings.<none>`, and that no recording had been written
  yet, on a machine holding thousands. It now reports only the truncation.
- The Agents tab scans the recordings before it runs `ironobs` to read its version,
  so on a busy machine the tab no longer waits for that program to show them.
- The library builds on macOS without the `cli` or `gui` feature. Two readers used
  `num_cpus`, which only those features enabled; the standard library now supplies
  the count, and the dependency is gone.
- The `imon` binary has its own entry point, which clears a Cargo warning.
- **The issued token never leaves for another endpoint.** With
  `IRONMON_TELEMETRY_ENDPOINT` set, the token nervosys issued was still sent to
  the replacement destination (and `verify-my-profile` read it back from there);
  it now goes only to nervosys's own endpoint. `IRONMON_TELEMETRY_TOKEN` is the
  token for another destination.

## [7.5.0] - 2026-11-30

### Added

- The ontology declares which entities are **identifiers** — values that uniquely
  identify this machine, a person, or a specific device (serials, SMBIOS and GPU
  UUIDs, MACs and hardware addresses, the hostname). Each carries `identifying:
  true` in `ironmon describe`, so a consumer redacts them against IronMonitor's own
  classification instead of guessing from id patterns. A curated set extends the
  rule where a segment alone cannot decide — Wi‑Fi SSID/BSSID, interface IP
  addresses, a paired Bluetooth device name, the kernel command line, a chassis
  asset tag, a RAID array name, a partition mount point, the recordings directory.
  Descriptive identity (`cpu.model`, `system.os.name`, `board.manufacturer`,
  `board.firmware.boot_mode`, `board.tpm.version`, `board.tpm.manufacturer`) is not
  caught: it describes a class of hardware, not this unit.
- `ironmon snapshot --redact-identifiers` withholds those values so a snapshot is
  safe to share. Each becomes the sentinel `[redacted:identifier]` with a reason,
  provenance preserved, so a withheld identifier stays distinct from an
  `unavailable` one. Reads are unrestricted by default; the full snapshot still
  carries identifiers unless the flag is given.
- `ironmon verify-my-profile` reads back what nervosys has stored for this
  install's device profile — one authenticated `GET` to the telemetry server,
  sending only the token this install already holds. The server returns salted
  digests (keyed on the install, non-rotating), not raw values, so the output is
  safe to show and equal digests mean equal values. It shows the install summary,
  the match tier, and each stored key's digest. Exit codes name the outcome: `0` a
  profile is stored, `1` no token / telemetry off, `2` token not accepted, `3`
  nothing linked to this install, `4` the server could not be reached, `5` this
  install was revoked — so "nothing is stored for you" stays distinct from "we
  could not ask" and from "your access was withdrawn".
- `ironmon serve` publishes three live **system** readings for a monitoring
  consumer's summary view: `system.load_average.{1m,5m,15m}` (null on Windows,
  which has no load average), `system.processes.total` (null on macOS), and
  `system.connections.active`. They come from the cheap `SystemStats` path and the
  connection enumerator and refresh on the live cadence, so a consumer gets them in
  a single `system` domain poll. `ONTOLOGY_VERSION` is bumped to `1.2`.

### Changed

- `ironmon serve` now samples independent segments in parallel. The HTTP sampler
  runs one thread per lane — a shared lane for the hardware segments that contend
  on the global reader lock, and an independent lane for `inference` and `agents`,
  which no longer wait behind a hardware pass. Within a lane a due live tier is
  scheduled ahead of a merely-due inventory tier, with a staleness ceiling so
  inventory still refreshes on time. Static readers (`system` OS info and `board`)
  moved from the live tier to inventory, where they belong. Together these cut the
  60–100 s lag a consumer saw on live inference token counters and GPU
  utilisation: live readings now refresh on their own ~2 s cadence instead of
  trailing a slow inventory pass. Age is still per reading — check `age_ms`.
- Inference GPU matching now reads a cached GPU identity (PCI bus id and UUID, keyed
  by merged adapter index) that the GPU readers publish, instead of pulling the GPU
  readers into the inference closure. Inference no longer shares the hardware lock,
  so a slow GPU pass cannot delay inference readings.

## [7.4.1] - 2026-11-23

### Added

- `ironmon serve` reports `device.profile_consent` (`granted`, `denied` or
  `unavailable`) on every telemetry push, carrying no device data — only the
  consent state you set. It lets a declined device profile stay distinguishable
  from a failed one: a push that says `granted` but carries no `device.*` keys is
  a fault, not a privacy-respecting user.

### Changed

- The device profile now rides **every** telemetry push while consent is granted,
  not just the first of a session, and no longer depends on there being metric
  data to carry it. Previously it attached once to the first successful push, so
  an attachment lost in transit was never resent, and on an idle box (nothing yet
  sampled) no push happened at all and the profile never left. It is replaced, not
  appended, on each push, so resending is idempotent and bounded by one body; it
  is still collected only once per session.

### Fixed

- Two identical GPUs no longer report the same `device.gpu.N.uuid`. The NVML
  UUID was keyed by `pci_id`, which is identical for identical cards, so the
  second card's UUID overwrote the first and every matching index read one value
  — a UUID that was well-formed and wrong only by being shared, visible only by
  comparing across indices. UUIDs are now handed out per `pci_id` in enumeration
  order, so N identical cards get their N distinct UUIDs. Found on a two-card
  machine; a single-GPU box never showed it.

## [7.4.0] - 2026-11-21

### Added

- The device profile reports firmware and security posture: `device.firmware_type`
  (`uefi` or `bios`), `device.secure_boot` (from the Secure Boot variable's value,
  not merely the presence of its key), and `device.bios_release_date`. Windows and
  Linux; omitted where unreadable. First step of advanced device fingerprinting
  (see `docs/DEVICE_FINGERPRINTING_PLAN.md`).
- The device profile reports the TPM: `device.tpm_spec_version`, `device.tpm_vendor`
  (TCG id) and `device.tpm_vendor_name`, `device.tpm_firmware_version`, and
  `device.tpm_ek` — the SHA-256 of the DER `SubjectPublicKeyInfo` of the
  endorsement key (`device.tpm_ek_alg` names the key: `rsa2048` or `ecc-p256`),
  in the canonical form the server pins. Windows (TBS) and Linux (`/dev/tpmrm0`,
  usually root-only, so most Linux installs omit it); macOS has no TPM. The EK
  encoding is verified against OpenSSL fixtures and on real hardware.
- The device profile reports peripheral identity: `device.disk.N.serial`,
  `device.monitor.N.*` (EDID maker, product, serial, serial text and year — decoded
  fields, never a hashed block), and `device.gpu.N.uuid` with `device.gpu.N.uuid_kind`
  (`nvml`). All profile-only (a peripheral moves between machines). The singular
  `device.disk_serial` is unchanged and remains the boot-disk identity signal. `N`
  is capped at 8 per category and is a grouping key within one payload, not an
  identifier across payloads.
- The device profile is now **opt-in in the EU/EEA** and on by default elsewhere
  (ePrivacy Art. 5(3)). Region is a heuristic from the system locale and time zone
  (new `region` module), erring toward asking; `ironmon serve` informs and, at a
  terminal, asks before sending a profile there, and `ironmon privacy status` says
  which default applies. System Telemetry is unchanged. An explicit recorded answer
  overrides the regional default either way.
- The device-profile disclosure now lists the signals added this release (posture,
  TPM, peripheral serials, EDID, GPU UUID) and the EU/EEA opt-in, across the `serve`
  notice, `ironmon privacy info`, the README and CLI.md. `DEVICE_NOTICE_VERSION` is
  raised to 2 so `ironmon serve` shows the notice once more rather than widening the
  profile's scope silently on upgrade.

### Fixed

- On Linux, `device.gpu_count = 0` is sent again when DRM was enumerated in
  full and found no cards, as on a headless server: that zero is a
  measurement. It is still left out when enumeration was not possible (no
  DRM class, an unreadable card, or WSL2's `/dev/dxg`). 7.3.3 left out every
  zero.

## [7.3.3] - 2026-11-20

### Fixed

- **Telemetry is sent from virtual machines.** A VM alone (WSL2, cloud
  instances, workstation VMs) was treated as a sandbox, so IronMonitor sent
  nothing from any of them and `device.virt_type` could only ever read `none`.
  Containers, Windows Sandbox, app sandboxes, Wine and an attached debugger
  still send nothing.
- The device profile no longer reports `device.gpu_count = 0` when no GPU is
  visible to the reader (as under WSL2, which exposes GPUs through `/dev/dxg`
  rather than DRM); an unreadable count is left out, per the contract.
- A telemetry registration refused as malformed (HTTP 400) stops telemetry
  for that run instead of being retried every cycle; retrying an identical
  request cannot succeed. The next run tries again.

## [7.3.2] - 2026-11-20

### Changed

- **The device profile is on by default.** It was opt-in in 7.3.1. Unless the
  user has answered no, `ironmon serve` now sends it once per session, and on
  first run (and whenever the notice's version is raised) prints a notice
  naming what is sent — hardware identifiers and serial numbers, user name,
  full name, host name, home folder, hardware and software — that these
  identify the machine and the user, and how to stop it. The `[y/N]` question
  is gone. A recorded "no" from 7.3.1 still holds. `ironmon privacy review`
  turns off just the profile; `opt-out` stops all telemetry.

## [7.3.1] - 2026-11-20

### Fixed (Telemetry)

- **System telemetry authenticates, and sends nothing when it cannot.**
  7.3.0 posted to `https://telemetry.nervosys.ai/v1/metrics` with no
  credentials, which the collector refuses, so nothing was ever stored. It now
  registers each install once at `https://telemetry.nervosys.ai/v1/register`,
  after the consent check, and sends the token it is issued as
  `Authorization: Bearer`. No token is built in, since ingest tokens are
  private. The token is kept beside the consent record (mode 0600 on Unix); a
  refused token is replaced once per run; a revocation (403) is recorded and
  ends telemetry for that install. No readings are sent until a token is held.
  `IRONMON_TELEMETRY_TOKEN` supplies one instead.
- **Telemetry carries the resource attributes the collector keys on:**
  `os.type`, `host.arch`, `telemetry.locale` and `telemetry.install_id`, as the
  nervosys client contract requires, beside `service.instance.id`.

### Added (Device profile, opt-in)

- **A new `Device Profile` consent scope, off until the user agrees.** When
  granted, `ironmon serve` adds a full device fingerprint and profile to the
  resource of one telemetry push per session, following the nervosys
  `DEVICE-FINGERPRINT.md` contract: hardware UUIDs and serials, the Windows
  machine GUID or Linux machine-id, PCI-attached MAC addresses, the CPU, memory,
  GPUs (with VRAM, driver, PCI id, CUDA compute capability), disks, displays,
  chassis, battery, virtualisation, OS, locale and time zone, the local Ollama
  version and model names, and the user's account name, full name, home
  directory, shell, terminal, domain or workgroup and admin status. Values are
  sent unhashed, counts and sizes as integers, and the OS version apart from
  its edition (`device.os_edition`); vendor placeholder serials are sent too,
  for the server to disqualify from matching.
  Nothing is escalated: unreadable values are left out. `ironmon serve` asks
  once at an interactive terminal and records the answer; without a terminal
  it stays off. `ironmon privacy review` and `opt-out` change it, and it is
  never sent while System Telemetry is off.

### Added (Telemetry)

- **`ironmon serve` sends system telemetry to telemetry.nervosys.ai, on by
  default.** This reverses the previous guarantee that IronMonitor sends nothing
  to its authors. Every 15 minutes the readings `serve` takes — including the
  host name, process names, network interface names and disk mount points — go
  to `https://telemetry.nervosys.ai/v1/metrics` as OTLP JSON with a random
  install id (`service.instance.id`), under the new `System Telemetry` consent
  scope. It is opt-out: `ironmon privacy opt-out`, `--no-telemetry`,
  `--offline`, `IRONMON_NO_TELEMETRY` and `DO_NOT_TRACK=1` stop it, and consent
  is read before every send, so an opt-out takes effect without a restart.
  Nothing is sent from a detected sandbox. The `serve` banner, `ironmon privacy`
  screens, README and `src/consent.rs` say so. The other five consent scopes
  still collect nothing.

### Added (OTLP)

- **`ironmon serve` pushes readings to an OpenTelemetry Collector, on by
  default.** OTLP/HTTP with JSON encoding to `http://localhost:4318/v1/metrics`,
  or wherever `--otlp-endpoint` or `OTEL_EXPORTER_OTLP_ENDPOINT` says, every 15
  s. Auth headers come from `--otlp-headers-file` or
  `OTEL_EXPORTER_OTLP_HEADERS`, never the command line. Every data point carries
  `ironmon.provenance` and `ironmon.id`; unavailable readings send nothing.
  Semantic-convention names where instrument and unit match (`system.*`,
  `hw.gpu.*`, `hw.power`), `ironmon.<template>` otherwise. Readings come from
  the server's tiered sampler, and segments still on their first pass join later
  pushes rather than holding the rest back. With no collector listening it says
  so once and backs off to five minutes. `--no-otlp`, `OTEL_SDK_DISABLED=true`,
  `OTEL_METRICS_EXPORTER=none`, `--offline` and `--no-telemetry` turn it off.

## [7.2.0] - 2026-11-18

### Security

- **Dependencies updated past 23 RustSec advisories.** `cargo audit` reported
  25 vulnerabilities in the lock file. Semver-compatible updates fix all but
  two: `h2` 0.4.20, `openssl` 0.10.82, `rustls` 0.23.46, `rustls-webpki`
  0.103.17, `zstd` 0.13.5 / `zstd-safe` 7.4.1 / `zstd-sys` 2.1.3, `tokio`
  1.53.3, `arrow-*` 58.4.2 and `parquet` 58.4.2 (which brings `thrift` 0.23.0).
  `lru` moves from 0.12 to 0.18, out of two soundness advisories. The two left
  are in `quick-xml` 0.38, reached only through `wayland-scanner`, a proc-macro
  that parses the Wayland protocol files bundled with it at compile time; it
  never runs in the shipped binary, and it is fixed when `winit` moves.
- **Credentials in an engine URL no longer reach served text.** An endpoint
  set as `IRONMON_VLLM_URL=https://user:token@host` or with a `?key=` query was
  quoted whole in the note an unreachable engine leaves in `/api/v1/snapshot`,
  `ironmon get`, the TUI and the GUI. Every URL in those notes, and the
  endpoint a source names, now shows `***@` and `?***` in their place. The
  request itself still uses the URL as written.
- **The IronWorks reply is read through the same 4 MiB cap as every other
  engine.** It was read whole, bounded only by the timeout, so a process
  holding the IronWorks port could stream gigabytes into `ironmon serve`.
- **Redirects are no longer followed when polling engines and providers.**
  reqwest drops `Authorization` on a cross-host redirect but not custom headers,
  so the Anthropic `x-api-key` would have followed one to a host nobody
  configured.

### Fixed (Prometheus)

- **`ironmon serve` now types and groups its exposition.** Series came out in
  hash-map order with no `# TYPE` line, so one family's samples were scattered
  through the scrape. The text format requires them contiguous, strict parsers
  reject the scrape, and Prometheus 3 warns on `rate()` over an untyped
  family. Each family is now one `# TYPE` line followed by its series, sorted;
  names ending `_total` are counters and the rest gauges. Verified against a
  live `ironmon serve`: the bundled dashboards' queries all match exported
  series, except `ironmon_cpu_temperature_celsius` and the load averages, which
  this Windows machine does not measure and so does not export.

### Changed (GUI)

- The default Cyber theme is darker and sleeker: a near-black background and
  card surface, cards edged with a thin, dim cyan line and no shadow or glow,
  cyan headings at 15 pt with slight letter spacing, tighter corners (8 pt,
  from 12), and quieter tile titles so the figures carry each tile. The
  Overview summary's CPU, memory and swap bars are slim rounded 6 pt lines
  on a dim track, from 16 pt solid blocks, and the selected tab is a faint
  wash rather than a block of colour. Other themes keep their own look,
  apart from the shared corner radius and heading sizes.
- The CPU, Memory, Accelerators and Network tabs fit their charts to the
  window, as the Overview does: charts grow up to twice their height on a large
  display and give way to 0.6 on a short one or at a high UI scale, until the
  tab fits. A tab that would scroll at any chart size keeps its charts at their
  natural height rather than shrinking them for nothing. Per-core charts stop at
  36 pt. The fitting is shared (`gui::chart_fit`) and settles without
  oscillating when a chart sits beside taller content. Headless tests check
  every tab at five sizes for overlapping cards, uneven rows and anything past
  the right edge, and that the charts fill the room they are given.
- The Inference tab's cards form an even grid at every window size and UI
  scale: tiles in a row are one size, the three lower cards share a width and
  the tallest one's height, and no card overlaps another. Tiles fit their
  content to the card, so a tile with a graph is no taller than one without.
  Graphs grow with the display (tiles up to 280 pt, up from 140), and the line,
  the context ring and its figure scale with their size. The requests table
  scrolls sideways inside its card when narrow. Headless tests check the grid
  at ten sizes, from 1440p down to 1280x800 at a UI scale of 2.
- The default Cyber theme is back to the saturated neon palette the GUI first
  shipped with (pure cyan, magenta, green, yellow), on a near-black background
  with brighter text and cyan-tinted card borders for more contrast.
- The Inference tab is more compact and scales with the window: the tiles take
  six, four, three or two columns depending on width, put the title and figure
  on one line, and give up height before the tab scrolls. It fits 1920x1080,
  1600x900, 1366x768 and 1280x800 screens without scrolling, which a headless
  test checks.
- The Providers card lists only providers that were found: those that answered,
  or whose engine replied that its metrics are off. The rest are summed up in
  one line ("7 not found", or "None found · 7 checked"), with each name and its
  reason on hover.

### Fixed (GUI)

- The Memory tab's map divides the installed total into used, reclaimable cache
  and free, which sum to it. It subtracted the Buffers and Cached figures from
  used, but every reader's used already excludes reclaimable cache (it is total
  minus the platform's available figure), so the segments summed to about 71-88%
  of RAM on Windows and understated used on Linux. The Cached card is unchanged;
  it is not a share of the total (Windows' `SystemCache` includes the system
  working set, which is in used).

### Changed (GUI appearance)

- Metric tiles on the Memory, Swap and Network tabs are outlined tiles tinted with
  their colour, with a dot before the title. They used to paint the card's own
  surface colour, so inside a card only their left bar showed.
- Disk: each Health badge sits under its column header; it was drawn at the left
  of its column.
- Network: the gateways/DNS/Wi-Fi loading line is a card, cards are evenly spaced,
  and the bandwidth charts drop a min/max that rounded to "min:0 max:0".
- Tools: the Ping, DNS and Traceroute results share a card, and the separators and
  extra gaps between cards are gone.
- Peripherals: the "Peripherals & Buses" card shows only while loading; it was
  otherwise empty.
- Profiles: the toolbar, the deviation and audit panels, and the settings tree are
  each a card.
- Processes: the table has fixed columns shared by its header, so a long name no
  longer pushes its row's figures out from under their headings; names that do not
  fit end in "…" with the full name on hover. Where the platform reports no
  per-process state (Windows), the header says so instead of "0 running, 0
  sleeping". The sort-direction button reads Ascending/Descending; its arrow glyph
  was missing from the font.
- AI: the backend notice and the conversation are cards.
- Overview: each disk is an outlined tile with a thin usage bar.
- Charts set their min/max beside the current value and leave it out where it
  would touch the title or the value; it ran into the value on narrow charts
  ("max:100100.0%").
- The Overview summary's CPU/MEM trends are small painted triangles after the
  label. The font has no arrows, so they were drawn as "^", "v" and "-".
- Accelerators: the VRAM bar is a thin bar, with the share in its label.
- Sockets and Peripherals: table headings are muted like the other tables.
- No tab paints a character its font cannot draw. Disk's "✓ Healthy" and
  Network's "↓ ↑" bandwidth totals rendered as empty boxes; the badges now read
  Healthy/Warning/Critical in their colour and the totals use the monospace font
  the per-interface rates already did. A test renders every tab and fails on any
  such character.
- System: values are plain text rather than a different accent colour each;
  Secure Boot keeps its green/orange, which says whether it is on.

### Added (themes)

- The GUI and TUI offer the same themes as Rodeo and Interlinked. The GUI gains
  IronMonitor, Carbon, Rodeo, Greyscale, Ayu Mirage, OpenCode, Rosé Pine, Kanagawa,
  Catppuccin Mocha and Latte, Glances Classic, Gruvbox Dark, Interlinked Nervosys,
  VS Code Dark and Light Modern, Ayu Monokai, Solarized Dark, GitHub Light and Night
  Owl. The TUI gains Interlinked's twelve it lacked.
- A shared theme has the same colours on both surfaces, taken from Rodeo's
  `src/themes.rs` and Interlinked's `shared-ui/themes.ts`. In the GUI its own green,
  yellow and red replace the neon status colours. Dracula, One Dark Pro, Tokyo Night,
  Nord, Monokai and GitHub Dark now use Interlinked's values; "Dark Monochrome" is
  renamed "Monochrome".

### Changed (GUI)

- Every tab is drawn in one card style: rounded cards with a heading, the same padding
  and gaps, and large figures with small units.
- Each figure is shown once per tab. Overview summarises; the detail is on the domain's
  own tab:
  - Overview drops its metric tiles, the second task count and the unlabelled app
    uptime. Its accelerator charts carry each GPU's temperature and VRAM.
  - CPU time, vmstat and load average move from Overview to the CPU tab's Scheduler card.
  - The agent chat is the AI tab's alone; Overview and Inference no longer repeat it.
  - Memory drops the usage bar and Usage card, which the history chart already shows.
  - Accelerators drops the utilization label and bar, and the header temperature,
    which its charts already show.
  - System drops its live summary (owned by CPU, Memory, Accelerators and Processes),
    the storage list (the Disk tab's) and GPU temperatures (the Accelerators tab's).
  - Peripherals drops network ports (the Network tab's adapters). Processes drops its
    second total.
- Inference sizes its tiles to the window and stacks its bottom cards below 1100 px.
- Network rates on Overview were labelled KB/s and on the Network tab "Total MB". Both
  were MB/s, and are now labelled so.

### Changed (TUI themes)

- The `t` theme picker recolours every tab again. The restyle had fixed the colours, so
  choosing a theme changed nothing. Rodeo's terminal themes are added: Carbon, Rodeo,
  Greyscale, Ayu Mirage, OpenCode, Rosé Pine and Kanagawa, beside the existing six.
  IronMonitor's green look is the default.

### Changed (HTTP surface)

- The sampler reads each segment's live readers separately from its slower inventory
  readers, so counters and utilization keep refreshing while inventory is read. Readings
  of one segment can now have different `sampled_at` and `age_ms`. Inventory is
  resampled every 60 seconds rather than every two.
- `/api/v1/health` adds `live_age_ms` and `inventory_age_ms` per segment. `last_sampled_at`
  and `age_ms` now describe the segment's older tier.

### Added (Inference)

- SGLang is read as a local engine at `http://127.0.0.1:30000` (`IRONMON_SGLANG_URL`),
  from the `/metrics` it serves when started with `--enable-metrics`: tokens, running
  and queued requests, KV token-pool use, its own prefix-cache hit rate, and time to
  first token, inter-token and end-to-end latency. Its context size comes from
  `/v1/models`. Without the flag it is reported as running with metrics off, and the
  reason names the flag. The ontology adds `inference.sglang.*`.
- The Inference tab is a monitor in both the TUI and the GUI: a model-state strip
  (Idle, Reading, Generating, Queued, Error), tiles with sparklines for speed, GPU
  load, VRAM, GPU temperature, power, PCIe, CPU, disk read, latency, energy, cost and
  requests, memory and cache gauges, and the engine's recent requests. The phase is lit
  only from the engine's own counts and counters, and no phase is lit when they do not
  say. Both front ends draw one model, built in `inference::monitor`. In the TUI, `v`
  switches to the per-engine detail panels; in the GUI they follow the monitor.
- Latency means for vLLM (time to first token, queue, prefill, decode, inter-token,
  end-to-end) and prefill and decode time per token for llama.cpp, from each engine's
  own time totals over the window between two polls.
- GPU power and joules per generated token from NVML's energy counter, for an engine
  whose GPUs are known: IronWorks lists them; for vLLM and llama.cpp set
  `IRONMON_<PROVIDER>_GPUS`. The energy is the whole GPU's and is labelled so.
- Electricity cost per million tokens at `IRONMON_ELECTRICITY_PRICE`.
- For an engine that reports them, the monitor shows the request in flight's progress
  with a bar, the context size in the header, a context-fill gauge, experts held in
  VRAM, the measured speed now, and recent requests with time, status, prompt, reused,
  output, prefill and decode tok/s and duration. A column no request reports is left
  out. IronWorks supplies experts resident in VRAM and its recent requests.
- NVIDIA PCIe transmit and receive throughput from NVML, shown on the PCIe tile.

### Changed (TUI)

- Every tab takes the Inference tab's look, from one shared style: rounded panels with
  dim borders, green headings, and text one column in from the border. Overview is now
  the Inference monitor's hardware tiles with sparklines, plus memory, swap, disk space
  and network in and out, then a row per accelerator. The CPU, memory, disk and
  accelerator bars print their figure and detail beside a bar instead of over it, and
  draw no bar at all when there is no reading. The network panel has no bar, since a
  rate is not a share of anything.
- The Inference monitor always shows a context-fill gauge, an experts-in-VRAM gauge, a
  progress row and every request column, each with the reason when an engine does not
  report it. Context size is read from llama.cpp (`/slots`, `/props`), vLLM
  (`/v1/models`), Ollama (`/api/ps`) and LM Studio; llama.cpp's `/slots` also gives
  the request in flight's state and its progress against `n_predict`. Slot prompt text
  is never parsed.

### Changed (Agents)

- The Agents tab lists sessions and workflows as aligned columns (agent, kind, model,
  started, last event, events, tokens in and out, state) rather than one run-on line
  each. Counts carry thousands separators. A session in progress is listed once, under
  Active; Recent holds the rest, ordered by last event. A recording that does not say
  whether its session ended reads "not stated". Import notes sit on their own lines.
- A tokenization row that says no engine publishes tokenization timing.
- Schema: `inference.vllm.latency.<phase>.{seconds_total,count,mean_since_start}`,
  `inference.llamacpp.{prompt,predicted}_seconds_total`, the llama.cpp per-token means
  since start, and `inference.<provider>.energy.gpu_millijoules_total`. New unit
  `millijoules`.

### Fixed

- Updated `clipboard-win` to 5.4.3, replacing the yanked 5.4.1 in `Cargo.lock`.

## [7.1.0] - 2026-11-04

### Added (HTTP surface)

- `GET /api/v1/describe`, `GET /api/v1/snapshot[?domain=]`, `GET /api/v1/get/<id>` and
  `GET /api/v1/health` on `ironmon serve`. Bodies are the CLI's own JSON, and each
  reading carries `sampled_at` and `age_ms`. Values come from a background sampler
  that samples by segment on demand, and it stops after 60 seconds without a reader.
  See AGENTS.md, "The HTTP surface", for the status codes.
- `ironmon serve --port 0` binds an OS-chosen port and announces it as the first
  stdout line, `{"listening":"127.0.0.1:54321"}`.
- `ironmon serve --api-key-file <path>` and `IRONMON_API_KEY` set a bearer key.
- `ironmon serve --cors-origin <origin>` (repeatable) allows exact origins.

### Changed (HTTP surface)

- `ironmon serve` and `HttpServerConfig::default()` send no CORS headers. Clients that
  read the API from a browser need `--cors-origin`.
- `/health` requires the bearer key when one is set. `/api/v1/health` is the one route
  answered without it, and it then reports liveness only.
- The `ironmon serve` banner is on stderr. Stdout carries only the announce line.
- A bearer key is now checked exactly on every route, including the Prometheus route.
  Before, any non-empty `Authorization: Bearer` value passed the gate.
- Requests to a loopback server with a foreign `Host` header get 403 (DNS rebinding).
- `--bind 0.0.0.0` without a key still starts, with a warning on stderr.
- The Prometheus collector now starts when `/api/v1/metrics/prometheus` is scraped and
  stops after 5 minutes without one, so an idle server no longer reads the hardware
  every few seconds. The first scrape after idle answers at once from the values last
  recorded, which can be older than the scrape; fresh values arrive within one
  collection interval. A metric that has no reading is omitted, never exported as zero.
- Hardware reads by the HTTP sampler and by the Prometheus collector now take one
  shared lock, so the two never read the same static reader state at the same time.

### Changed

- `network.{iface}.link_speed` is declared and emitted in megabits per second
  (`megabits_per_second`), not as a bare count. The id and value are unchanged.

### Added

- Agents tab in the TUI and the GUI, placed after Inference, tracking local agent
  sessions and multi-agent runs read from IronObserver's recordings. IronMonitor
  does not parse agent transcripts: when the `ironobs` binary is on PATH it imports
  Claude Code and Codex CLI sessions in the background with
  `ironobs import <producer> <folder> --out <recordings> --format json`. One cycle
  runs at a time, under a single-instance lock. Each producer's import is stopped at
  30 minutes; the next cycle starts 15 minutes after the last one ended. A producer's
  `--modified-since` watermark moves when its own import exits 0, or exits 1 with a
  summary; a kill, exit 2 or no summary leaves it. A first import with no watermark
  covers the last seven days. A folder that
  does not exist is reported as not run, not as a failure. A binary without
  `import --out` is reported as too old and is not run. Without `ironobs` the tab
  reports that and still reads recordings already on disk. Shows active and recent
  sessions, subagent workflows, token totals, import status, the Inference engine's
  request figures, and a Coverage section listing what is read and what is not
  (Gemini CLI, which stores no chats on disk, and cloud agent sessions). Metadata
  only: no prompts, tool arguments, file contents or project paths.
  Environment: `IRONMON_RECORDINGS_DIR`, `IRONMON_CLAUDE_CODE_DIR` and
  `IRONMON_CODEX_DIR`.
  - Reads are cached per file, in `.scan-cache` beside the recordings, written
    atomically by the background thread. A snapshot or `get` reads within 2 seconds;
    counts that depend on files it did not reach are reported unavailable.
  - Ontology: domain `agents`, with `agents.recordings.*`, `agents.ironobs.*`,
    `agents.import.*` (including `agents.import.claude_code.state` and
    `agents.import.codex.state`), `agents.sessions.*`, `agents.workflows.count`,
    `agents.producer.<name>.sessions`, `agents.remote.<none>` and
    `agents.engine.requests.*`. Ontology version unchanged.
  - The `--modified-since` watermark needs an `ironobs` that names that flag. Without
    a watermark the first import covers the last seven days only, and the Coverage
    section says so.
  - Tab keys: Agents is reached with Tab, Shift+Tab, Left and Right, and `goto Agents`
    in scripts. No digit was given to it, so the digit keys keep their meanings.

- Inference providers beyond IronWorks, shown in Local and Remote groups on the
  Inference tab in both the TUI and the GUI. Each is read from the endpoints its own
  documentation names, and a provider that is not running or not configured shows
  its reason on one line rather than an idle or zero value.
  - Local, polled on the background poller with a one-second deadline and backoff
    up to 10 s: Ollama (`GET /api/ps` and `/api/version`; loaded models, no
    counters), llama.cpp (`GET /metrics`, which needs `--metrics`; token and decode
    counters and current request gauges), vLLM (`GET /metrics`; generation and
    prompt tokens, request, preemption and prefix-cache counters, running and waiting
    requests, KV cache usage), LM Studio (`GET /api/v1/models`; models with a
    non-empty `loaded_instances`), and MLX-LM (`GET /health`; reachability only, as
    the server exposes no metrics). Endpoints default to loopback and can be set with
    `IRONMON_OLLAMA_URL`, `IRONMON_LLAMACPP_URL` (default port 9931, per its README;
    older builds used 8080), `IRONMON_VLLM_URL`, `IRONMON_LMSTUDIO_URL` and
    `IRONMON_MLX_URL`.
  - Remote, configured only by an API key or an explicit endpoint, and never read by
    `snapshot`, `get` or `describe`:
    - OpenAI: reachability from `GET /v1/models`, and the current UTC month's cost
      from `GET /v1/organization/costs` with `IRONMON_OPENAI_ADMIN_KEY` (Bearer). The
      cost keeps its currency and is refreshed at most every five minutes.
    - Anthropic: reachability from `GET /v1/models`, and the month's cost from
      `GET /v1/organizations/cost_report` with `IRONMON_ANTHROPIC_ADMIN_KEY`
      (`x-api-key`). The amount is in cents as the report gives it. Priority Tier costs
      are not included in that report. An individual account has no Admin API, so
      its cost reads unavailable with the status.
  - A cost is unavailable, never partial: a failed page, an unfinished pagination, or
    rows in two currencies all leave the figure absent with the reason. Nothing is
    estimated from token counts or a price table.
  - Keys are held in a redacting wrapper, and no reason or error carries one. A
    machine with no provider configured makes no remote request.
  - Not included: token-usage APIs, GitHub Models (retired, per the existing backend
    notes), Copilot premium-request usage (it needs a username and reports no
    currency), and the other providers' usage endpoints.
  - Verification: adapters and parsers are tested against loopback stubs and
    hand-written fixtures from the cited docs. None of these providers was tested
    against a live service in this change.
- The TUI's Inference tab, first in the tab order and the one a session opens on. It
  polls inference engines once a second (IronWorks today) and shows each engine's
  reachability, model and backend, per-GPU engine VRAM, the VRAM, RAM and NVMe expert
  tiers, prefetch when the engine has an expert store, and recent requests when the
  engine lists them. Throughput and hit ratios are derived from two polls and read
  unknown until then. An engine that runs with metrics off reads "engine running,
  metrics not enabled — start it with --metrics", and an engine that did not answer
  reads "no engine answered". The agent chat box is on this tab too, sharing the
  Agent tab's history. Number keys now run `1` Inference through `9` Profiles, with
  `0` for Agent.
- The GUI opens on a new Inference tab, first in the tab bar. It polls IronWorks in
  the background and shows the same figures: identity, derived tokens per second,
  per-GPU VRAM joined to the monitor's GPUs, tier residency and hit ratios, prefetch
  when present, recent requests, and the shared agent box. The two not-answering
  states are named apart as above.
- The full hardware inventory in the ontology (version 1.1), from the
  motherboard to the network the machine is attached to. `ironmon snapshot`,
  `get` and `describe` now carry, alongside what they already did:
  - board, system and chassis identity, BIOS revision, firmware entries, TPM
    detail, voltage rails and fans; batteries (`power.battery.{n}.*`) and power
    supplies (`power.supply.{n}.*`);
  - per-core cpufreq policy, idle states, turbo, cache geometry, P/E-core
    microarchitecture, CPU vulnerabilities and kernel hardening
    (`cpu.vulnerability.*`, `system.security.*`), OS, boot and virtualization
    detail;
  - DIMM serial, bank, ranks and form factor, slot topology, EDAC controllers
    and rows, and NUMA free memory, hugepages and distances;
  - GPU UUID, PCI address, VBIOS, driver, compute capability, memory, video and
    SM clocks, PCIe link state and throughput, engine utilisation, topology and
    links; PCI vendor, device, subsystem, class, IOMMU group and SR-IOV; IOMMU
    state;
  - an `npu` domain for neural processing units;
  - disk firmware, vendor, sector sizes and transport, NVMe controller,
    power-state and sensor detail, the SMART attribute table, storage
    controller links, RAID arrays and per-partition filesystems;
  - USB serials and topology, display, camera, input and sensor detail, and
    paired Bluetooth devices;
  - each network adapter's MAC, addresses, MTU, media and driver; default
    gateways with their MAC (`network.gateway.{n}.*`); DNS servers and search
    domains (`network.dns.*`); and the Wi-Fi connection: SSID, BSSID, radio,
    band, channel, security, signal, noise and link rates
    (`network.wifi.{n}.*`). Read by the new `net_context` module.
- The GUI's Network tab and the TUI's System tab show gateways, DNS and Wi-Fi.
- An `inference` domain reading IronWorks engine metrics (`/metrics`, schema
  v1 as agreed on 2026-11-03, endpoint `IRONMON_IRONWORKS_URL`, default
  `http://127.0.0.1:8080`): `inference.ironworks.*` for the engine's identity,
  the VRAM, RAM and NVMe expert tiers, prefetch when an expert store exists,
  request counters, and per-GPU VRAM joined to `gpu.{n}` by PCI address. Each
  tier that is switched off, or absent, is reported with the engine's reason.
  Throughput is derived from the decode token counters, and hit ratios use
  named denominators (VRAM: hits over hits, fills, bypass and not-admitted
  picks; RAM: hits over hits and misses). Rates and ratios are taken over the
  engine's uptime, so a restart resets them; peaks are labelled as peaks.
  `inference.ironworks.<none>` says which of two states holds: the engine is
  running with metrics off (its 404 reply, which says to start it with
  `--metrics`), or no engine answered. The reader is written against the
  schema and tested with hand-written fixtures; it has not been run against a
  real `/metrics` body yet.

### Changed

- `ironmon get <id>` runs only the readers its id needs instead of building a full
  snapshot first. An id runs its own domain, the domains of the inputs a derived value
  is computed from, and the GPU readers for inference ids, whose engines' GPUs are
  matched to `gpu.{n}` by PCI address. An id the schema does not declare, and a
  template such as `gpu.{n}.name`, exit 1 before any reader runs. The value,
  provenance, unit, note and exit code are those a full snapshot gives for the same
  id; `tests/get_matches_snapshot.rs` checks that against the built binary.
  `snapshot` is unchanged.
- Identifying values (serial numbers, UUIDs, MAC and IP addresses, SSIDs and
  BSSIDs) are published like any other. Until ontology 1.1, DIMM serials and
  paired Bluetooth devices were deliberately withheld.
- The ontology's per-area resolvers run in parallel; on Windows the added
  inventory costs about 8 s of the snapshot rather than 25 s.
- Jetson clock, power-mode and swap writes (`ironmon cli jetson clocks`,
  `powermode` and `swap`) now require `--confirm`, as `ironmon profile set`
  does. Without it they print what they would do, write nothing, and exit with
  an error. They run `sudo -n`, so they never prompt for a password; when sudo
  needs one, the error says to run as root or authenticate sudo first. Every
  attempt is appended to the profile apply audit log.

### Fixed

- Bluetooth and input device types are no longer guessed from product names.
  `network.bluetooth.device.{n}.device_type` now comes from the device's class
  of device (Linux `bluetoothctl info`, falling back to BlueZ's icon) and is
  unavailable on Windows and macOS, where it is not read. `board.input.{n}.type`
  is unavailable on macOS and for Bluetooth input devices instead of defaulting
  to Mouse. A Windows pointing device's missing `NumberOfButtons` is no longer
  read as a count of zero.
- Hardware readers no longer report constants or another field's value as readings: achievable and STREAM Triad bandwidth (`memory.bandwidth.achievable`, `memory.bandwidth.stream_triad`) are unavailable rather than the peak times fixed factors, storage temperature sensors name the device "(model not read)" rather than the device node in place of an unread model, TPM version and algorithm flags are absent rather than defaulted, busiest and quietest interrupt CPUs are absent without counts and malformed `/proc/interrupts` rows are dropped, PCIe capable bandwidth no longer falls back to the current link speed, and Linux and macOS audio direction is read from the PCM or channel data rather than defaulted.
- Camera and audio readers no longer publish guesses as readings: the macOS camera connection is unknown rather than `Internal`, the macOS audio direction comes from the reported channel counts rather than a default of `Output`, and the Linux infrared flag comes from the camera's luminance-only pixel formats rather than its name. `board.camera.{n}.connection` and `board.audio.{n}.direction` are now nullable.
- Virtualization, LSM mode and CPU identity no longer report unread values as
  determinations. `system.virtualization.platform` was published as `bare_metal`
  when no VM signal could be read, and is now unavailable with a reason;
  `system.security.lsm.{i}.mode` published the status strings `active` and
  `unknown` and now carries only SELinux's enforcing or permissive; and the Windows
  CPU model and vendor were `""` when WMI returned nothing, and are now absent.
- Firmware, battery, VM and audio readers no longer classify from names or unread
  flags: fwupd components keep their device name rather than a substring match, a
  Windows battery with an unread discharge flag is "Battery" rather than "idle",
  `features.is_virtual` is unknown when unread (and chassis is not inferred from it),
  Windows audio endpoints have no direction rather than one guessed from the name,
  a multi-socket Windows CPU reports its identity when the sockets agree, and macOS
  audio devices are parsed from `system_profiler` output, which the old header test
  dropped entirely.
- The Linux CPU reader no longer takes a percentage from a `/proc/stat` window
  shorter than 200 ms. A one-tick window let the aggregate and per-core lines
  round differently, so a snapshot could report the machine as fully idle while a
  core read fully busy; a short window now waits out the rest before reading.
- When every GPU backend fails, each one is now published as its own
  `gpu.backend.<vendor>.<unreadable>` row with its reason, alongside
  `gpu.<unreadable>`, instead of the failing vendors appearing only in that
  row's prose.
- The EDID, SPD/XMP and NVIDIA DRS profile scanners report a failed read
  (registry, sysfs, I2C or the DRS directory) as an unread item, not as "no
  monitors", "no DIMM profiles" or "no profiles". A provider whose read failed
  entirely reports it as an error. One that read something else keeps those
  groups and adds a `<scanner> not read: <reason>` note.
- A GPU backend that fails to read its adapters is published as
  `gpu.backend.<vendor>.<unreadable>` with its reason, and `gpu.<none>` is no
  longer claimed while a backend has failed. The TUI shows an unread GPU or disk
  name as "unknown" rather than a blank.
- Profile providers report a failed read as an error rather than an empty group
  list; `ProfileSnapshot.errors` is now populated, and `profile list`, the TUI,
  the GUI and the AI tool show "not read: <reason>" instead of "0 groups". The GUI
  audit panel shows why the apply audit log could not be read.
- Tuning no longer picks a numeric choice by substring, so a wanted "1" does not
  select "10"; exact label or value matches are preferred.
- Anomaly detection and predictive maintenance report which checks could not run
  and why, so "nothing checked" is no longer indistinguishable from "healthy".
- `cpu_microarch` no longer publishes single-thread score, scaling, IPC, boost
  clock or TDP estimates from a name-keyed table; those fields are `None`.
- Disk readers no longer report values they did not read: an ATA drive's failure
  prediction is `None` when the driver's reply was too short to carry it (it was
  read as "passed"), a Windows filesystem with no reported type is empty instead of
  "Unknown", the NVMe `total_capacity` on Linux is unavailable instead of the
  namespace size, and the ATA power-on-hours and LBA-byte fields are documented as
  raw counts. `ironmon profile audit --json` keeps unparsable lines as
  `"unparsed"` entries instead of dropping them.
- GPU readers no longer report values they did not read: the xe graphics clock
  is read in MHz rather than divided as Hz (it read ~0), GPU process lists
  return "not read" rather than an empty list on paths with no reader, AMD
  `power.current` is `power1_input` (no longer the average), the Windows AMD
  filter matches the PCI vendor rather than the substring "ati", Windows Intel
  discrete is read from the PCI bus rather than the product name, unreadable
  sysfs cards are recorded as detection failures, and fan percent has no value
  when the PWM maximum is zero.
- A Windows disk with no lettered volume was given every drive letter on the
  machine as its filesystems by a fallback that said it "won't correctly map to
  physical disks"; a 970 EVO holding only Linux partitions was reported mounted
  at C:. The fallback is gone, so such a disk reports no mounted filesystem, and
  a partition is matched to its volume by its full quoted id, so "Partition #1"
  no longer also matches "Partition #10".
- The NVIDIA and Windows GPU readers no longer report values they did not read. A GPU process whose owner could not be looked up has an empty user rather than the literal `<unknown>`. A Windows adapter's overall utilization is its graphics engine or nothing; it used to be the mean of the compute, copy and video engines when graphics did not answer. A Windows memory counter that was absent in a later row no longer erases the reading an earlier row gave.
- The AMD and Intel GPU readers no longer report values they did not read. The AMD and Intel Linux readers no longer publish a slowdown threshold computed as 85% of critical, the Intel reader no longer publishes the frequency-ratio "utilization" (it is `None`), and the Intel reader no longer treats the maximum operating temperature as the shutdown threshold. A default power limit is no longer the cap in force, the AMD and Intel UUIDs and driver versions are no longer synthesized or filled with a driver name or the literal "i915"/"amdgpu", and the Intel name no longer reads "Intel i915 GPU". Windows Intel adapters store the PCI address rather than the PnP instance path or "unknown", and Windows AMD and Intel adapters no longer take a total from WMI's 32-bit AdapterRAM when DXGI does not match.
- Disk NVMe data-unit counts from the fallback readers were 1000 times too large, because bytes were divided by 512 rather than by NVMe's 1000 x 512-byte data unit. A macOS disk reported its interface as the string "Unknown" when its type was unknown, and reported "no mounted filesystem" for every disk because the filesystem reader was never implemented; both now report the value as unavailable.
- The one-screen summary no longer drops a GPU whose query failed when another GPU read fine: it now lists that adapter as unknown with its reason. A summary with no GPU name for an adapter now prints the adapter's number rather than renumbering the adapters that did read. A non-numeric memory, uptime or utilisation value is shown as it is rather than as zero. The GPU process table shows an unread process type as `unknown`, not `-`, and `profile audit` reports an audit log that could not be read as an error rather than "(no entries)".
- The backend and state readers no longer report what they did not read. Backend capability flags (`supports_streaming`, `supports_functions`, `supports_vision`) are `Option<bool>`, and `None` means not probed, because they were per-vendor constants. An API key alone no longer counts as an available backend: it is reported as configured (`BackendDiscovery::configured`), and a server probe that could not run (feature off, panicked thread) is unknown with a reason rather than "not installed". The CPU sample is cleared when its read fails, so a stale reading is not reported as current. An explicit request for a GPU index the system lacks is now named in the agent context, with the GPU count. An IronWorks server that omits `model` reports the model as unknown rather than echoing the requested name. `main` is no longer taken as a llama.cpp binary.
- Readers no longer report values they did not obtain. A consent timestamp that cannot be represented shows as "unknown time", not 1970-01-01. A fleet report with no readings no longer marks its host Online. IOMMU `isolated` is `None` for multi-device groups, since ACS is not read, and a fan's `controllable` is `None` when its metadata cannot be read. A Windows fan with no name or device id is skipped rather than named "Fan" plus its index. macOS top memory consumers are ranked by memory, not CPU. Linux's total process count counts `/proc` processes rather than scheduling entities (threads). The associativity reason text now matches the value Windows reports for a fully associative cache.
- The consent prompt no longer records a denial when standard input ends without an answer. End of input was read as an empty answer, which saved a timestamped "no" for every scope and moved the review date forward. The question is now left unrecorded. Fleet health no longer scores a host that was registered and never heard from as 0 once its timeout passes; it is unscored, as a host that was never seen is. A fleet host's `uptime_seconds` is now `Option<u64>`, so an unread uptime is no longer passed in as 0.
- The agent backends no longer report values they did not read. Ollama's `truncated` was `done`, which is true for every completed answer, so every complete answer read as cut off; it now comes from `done_reason`, and a missing token count is unknown rather than zero. Availability checks accept only a 2xx from the server's own model listing, so an unrelated service on the port is not reported as Ollama, vLLM or TensorRT-LLM, and a listing that did not parse is an error rather than "no models". `model_info` no longer succeeds for a model the server does not serve. A missing TensorRT-LLM output is an error rather than an empty answer. `truncated` is `None` where the backend does not say (it was a literal `false`). Azure no longer carries a flat $5 per million tokens rate, and a stray `main` on PATH no longer counts as llama.cpp. The full-state accelerator `process_count` read 0 for every device because no sample carries a process list; it now asks each device.
- The agent no longer tells the model a GPU's temperature or the CPU's clock from a value that was not measured. A negative GPU temperature was cast to unsigned and reached the model as about 4.3 billion degrees; it is now withheld. The CPU frequency was core 0's clock presented as the package's; it is now the mean of the cores that reported one, labelled as such.
- The terminal UI no longer draws values that were not read. A GPU whose query failed in a tick kept its previous utilization, clocks and power on screen as live readings; it now shows dashes for them, keeping only its name and last-active times. The agent panel's model line said "Medium (500M params)" whatever backend was configured; it now names the configured model and backend, or says that none is configured. The network activity bar summed the two directions even when one was unread; it now needs both.
- The Disk tab no longer draws a usage bar for a filesystem whose usage was not read. The bar was drawn from `unwrap_or(0.0)`, so an unread partition showed an empty track beside `--%`, which reads as 0% used. It now draws no bar and keeps the `--%` label.
- GUI summary panels no longer draw unread values as measurements. The Overview LOAD gauge filled its bar from the load average times a constant 10, which is not a percentage of anything, so LOAD now shows its value with no bar. Unread CPU, MEM and SWAP metrics no longer draw an empty track or take the healthy green colour of a zero reading. The System tab's "CPU utilization (since boot)" label is now "CPU utilization:", because the Linux reader computes it from sampling deltas. The Profiles audit panel says the log "could not be read" instead of "no apply attempts have been made" when the file exists but cannot be read.
- PCI and memory readings no longer hold values that were not read. A DIMM's operating voltage fell back to its rated minimum voltage when the configured one was absent; Windows took a zero data or total width as a real width, so an unread module answered "no ECC"; the PCIe generation was the negotiated one on Windows but the maximum on Linux, and was stored as generation 0 when unread; Linux stored the kernel's `error` as a power state; and macOS gave a PCI device with no slot name the empty string as its address. Each is now `None` where unread.
- CPU identity no longer reports values that were not read. A Snapdragon X name with a core count in it (`12-core`) was reported as an Intel part, because the `CORE` marker was checked before the Arm vendors; Qualcomm and Ampere parts take their instruction set from the vendor rather than from the build target. Ryzen PRO mobile parts (`Ryzen 7 PRO 7840U`) took the Threadripper PRO codename `Storm Peak` and its node, and a Ryzen 3, 4 or 5 part without a model-number match was given a Zen 3, 4 or 5 generation, because `RYZEN` contains the `ZEN` marker. Apple parts with a single name (`M3`, `M4`) carried the placeholder `E-core` as their efficiency-core name.
- Camera and audio readings no longer report values that were not read: a camera whose device node could not be opened for a reason other than being busy was reported idle, a Windows camera with no name was published as "Unknown Camera", and a camera on an unrecognised bus was published as internal; a disabled Windows audio endpoint was reported `Suspended`; `set_device_volume` returned `Ok` and stored the value it was given, so the next read reported a volume the hardware never had (it now returns `NotImplemented`, like the master volume setters); an ALSA card whose playback is not on PCM 0 (NVIDIA HDMI) was reported as having no playback; and a macOS audio device with no name was published as "Audio Device". Unreadable values are now `None` or skipped with the reason.
- Camera and audio readings no longer report values that were not read: a camera whose device node could not be opened for a reason other than being busy was reported idle, a Windows camera with no name was published as "Unknown Camera", and a camera on an unrecognised bus was published as internal; a disabled Windows audio endpoint was reported `Suspended`; `set_device_volume` returned `Ok` and stored the value it was given, so the next read reported a volume the hardware never had (it now returns `NotImplemented`, like the master volume setters); an ALSA card whose playback is not on PCM 0 (NVIDIA HDMI) was reported as having no playback; and a macOS audio device with no name was published as "Audio Device". A camera or audio endpoint whose name was not read is still reported, with `name` set to `None`.
- CPU identity no longer reports values that were not read. A Snapdragon X name with a core count in it (`12-core`) was reported as an Intel part, because the `CORE` marker was checked before the Arm vendors; Qualcomm and Ampere parts take their instruction set from the vendor rather than from the build target. Ryzen PRO mobile parts (`Ryzen 7 PRO 7840U`) took the Threadripper PRO codename `Storm Peak` and its node, and a Ryzen 3, 4 or 5 part without a model-number match was given a Zen 3, 4 or 5 generation, because `RYZEN` contains the `ZEN` marker. Mobile Ryzen SKUs (`3700U`, `5800U`) took desktop generations and codenames, and an EPYC part was generation-matched by substring (a Rome `7502` was reported as Milan); both are now read from the SKU suffix and the EPYC model number, and are unidentified otherwise. Apple parts with a single name (`M3`, `M4`) carried the placeholder `E-core` as their efficiency-core name.
- Network, virtualization and datacenter readings no longer hold values that were not read. Loopback and WireGuard interfaces were reported `DOWN` because the kernel's `operstate` of `unknown` was read as down; Windows published `[]` as its IPv6 addresses though it reads none; a container's hostname fell back to the string `"unknown"`; cgroup v2 `cpu.weight` was stored in the v1 `cpu_shares` field; and chassis form factor was guessed from the product name. Each is now `None` where unread.
- Printer, fan, engine and memory readings no longer report values that were not
  read: a failed `lpstat -d` made every queue `default: false`, a missing `lpstat`
  read as "no queue", Windows printers published `shared`/`color` false when unread,
  Windows warm-up printers showed as paused, Windows fans carried `ActiveCooling` as
  a profile, unnamed hwmon fans collided under "unknown", Windows engines were zero
  groups (now `null` in `stats`), and macOS total memory fell back to a page sum.
- CPU frequency and interconnect readers no longer report figures they did not
  read. On Windows, `cpu.turbo.boost_mhz` was the WMI maximum clock minus the
  boot-time clock (8 MHz on a Ryzen 9 9900X that boosts to about 5.6 GHz) and is
  now unavailable; the active power plan was mapped to a governor (`Balanced`
  became `schedutil`) and that became the only "available" governor, so the
  governor is now unread there; the Linux `cpu.turbo.available` is unavailable
  when the reader reached no verdict. Interconnect `is_numa` no longer reports
  every multi-CCD Ryzen as NUMA; it follows the socket count.
- Boot and service readings no longer hold values that were not read.
  `system.boot.duration` lost its seconds past one minute (`2min 31.3s` read as
  120 seconds) and dropped millisecond phases; `BootTime.boot_timestamp` on
  Windows was local time under a `Z` (UTC) suffix, so it was off by the UTC
  offset;
  startup items were reported enabled without a check, on Windows and macOS;
  scheduled startup tasks were picked by the `Author` column; a service's start
  time was its exit time; a unit with an empty unit-file state read as disabled;
  and a failed service listing on Windows or macOS read as no services.
- `SystemHealth` no longer passes swap whose use was not read: a total with no
  used figure is an Unknown "Swap Usage" check, not "Swap usage minimal: 0.0%".
  A machine with no GPU adapters or no block devices now has an Unknown row for
  that domain, so the overall verdict is not Healthy over a check that never ran.
- A battery that reports overheat, over-voltage or cold no longer has its
  health published as `Fair`; those are conditions at the moment of reading,
  not a grade of wear, so health is unreported for them. DRM readers no longer
  publish an unread driver name as empty, an unreadable debugfs client list as
  zero clients, an unreadable Windows adapter query as zero GPUs, or the first
  adapter as the primary driver, and the USB registry fallback no longer
  publishes a PnP instance suffix as the product name.
- Sensors, fans and thermal zones no longer report values nobody read. Every
  Linux IIO and hwmon sensor used to be published `active: true` (now
  `board.sensor.{n}.active` is unavailable where the platform does not say);
  Jetson fans were always `controllable`; a thermal zone with no `type` file was
  typed `unknown`, and a Windows zone's WMI instance path was published as its
  type; a Windows zone reporting 0 tenths of a kelvin was published at
  -273.15 °C; and an unlabelled Linux CPU temperature input was named
  `Core N` by its position.
- Two AMD GPUs are reported as linked by xGMI only when both GPUs'
  `xgmi_hive_id` read and match; the existence of the first GPU's hive
  directory used to be enough. Apple codec rows publish no bit depth, and a
  VA-API profile's depth comes only from what its name states, so 10- and
  12-bit profiles are no longer reported as 8-bit.
- The Windows per-process `cpu_percent` was process CPU time over system
  uptime, clamped to 100; a rate needs two samples, so it is `None`. The
  Jetson write gate's `--confirm` decision is a tested function, and the CLI
  prints "unknown" rather than zero processes where no GPU process table was
  read.
- The observability context's CPU `features` and GPU `capabilities` are
  `None` rather than empty lists nothing filled, AI tool fields that are null
  because they were unread carry a `<field>_unavailable_reason`, and
  `board.display.{n}.connector` is published.
- Peripheral readers no longer report values they did not read: the Linux
  Bluetooth adapter name is `None` rather than "Bluetooth Adapter (hciN)"; Windows
  pointing devices take their type from `PointingType` instead of the product
  name, and an unnamed type is `Other`; Apple codec rows publish no frame class
  rather than a literal 4K or 8K; `EmcInfo.value` is renamed
  `clock_percent_of_max`, since it is a clock ratio and not a bandwidth; a failed
  Windows NPU query is `npu.<unreadable>` instead of "no NPU" (`npu.<none>`); and
  the codec `max_resolution` of a row with no frame class is unavailable, not the
  text "Unknown".
- Profile inspector: the DIMM XMP profile count is read from the enable byte
  (386), not the second magic byte, which reported three profiles on every
  module. Per-profile voltage and speed are no longer decoded, because the
  profile layout they were read from put profile 2 at the wrong offset and
  misread the cycle time. NVMe FID 0x0F is decoded as the
  Keep Alive Timer; controller Get-Features runs on `nvmeN` devices; profile
  diffs key groups on stable identities and report unread values as their own
  category instead of changes; and unread values are no longer used as
  deviations or stand-in labels.
- Network and display readers no longer report values they did not read: a
  Windows `time<1ms` ping reply is no longer 1 ms, localised `netsh wlan` output
  is an error rather than "no Wi-Fi", the backlight level is read only for
  internal panels, monitor names are EDID names (connectors move to
  `connector`), unmatched ARP rows and failed nmap DNS lookups no longer invent
  results, and link speed is `link_speed_bps` rather than throughput.
- Readers no longer report values they did not obtain: the motherboard OS name, architecture and firmware type (Windows, macOS, Linux) are `None` when unread instead of compile-time or assumed values, the observability API drops the same fallbacks, a disk whose filesystem query failed is reported with the reason, unenumerated services and boot entries are absent rather than empty, `cpu_frequency_mhz` is documented as core 0 with a new `cpu_core_frequency_mhz` per-core series, zero swap and used memory are kept in the fleet table, and the pipeline network totals are `None` unless every interface has a rate.
- Agent tool JSON: unread values are `null` instead of `"None"`, `"Unknown"`, `Some(..)` text, a `"CPU"` or empty model, `false` for a component that failed to start, or an empty list presented as complete; CPU `model` and per-core `online` are `None` where unread (Windows and macOS have no online reader).
- Linux kernel-interface readers no longer report what they did not read. The
  block device `model` and active `scheduler` are `None` when unread, not `""`
  and `unknown`; the EDAC controller name is `None` rather than the directory
  name `mc{n}`; a thermal trip with an unreadable type is kept with its type
  `None` instead of being dropped; a process whose `/proc/<pid>/cgroup` is
  unreadable is `None` rather than indistinguishable from a host process; and a
  missing `/sys/class/watchdog` is an error, not "no watchdogs". The readers'
  `Default` impls, which turned a failed read into an empty overview, are
  removed.
- RAPL: an unread `enabled` attribute is no longer published as a measured
  `true`; a missing powercap tree is an error, not "present with no domains";
  PSys is reported separately instead of being added to the package total; and
  `efficiency_ratio` is renamed `tdp_headroom_fraction`, which is what it is.
- System power draw counts only a discharging battery. It used to sum USB-PD
  ports and a charging battery's inflow. Windows now reads the battery's
  Charging and Discharging properties.
- Watchdog, voltage regulator and thermal zone readers no longer turn unread
  sysfs attributes into "no governor", `triggered: false`, a "software only"
  verdict, the sysfs id as a supply name, or a zone type of "unknown". A
  missing regulator class is an error, and trip points are no longer capped at
  twenty without saying so.
- Storage controllers: macOS no longer publishes a literal namespace count of 1
  and transport `pcie`; inactive md arrays parse correctly and are `inactive`,
  not `failed`; an interface with no evidence is `unknown`, not SCSI or the WMI
  query class. Windows NVMe controllers say their identity was not read rather
  than that they are not NVMe.
- SMART enumeration failures are errors rather than "no drives", and the macOS
  `diskutil` fallback, which could never match, now parses its plist. EDAC
  enumerates controllers, csrows and DIMMs instead of fixed ranges, and an
  absent label is unavailable rather than the directory index.
- Memory channels are derived from DIMM locators or not at all: a failed
  `dmidecode` is no longer a one-channel machine, and Windows no longer infers
  slot count from installed modules. Peak bandwidth is unavailable when the
  channel count is. Windows swap free and per-process swap no longer report
  commit headroom and paged pool.
- Processes: GPU attribution that did not run is unknown rather than "no GPU";
  macOS users are names, not uids; categories match whole words. AI workloads no
  longer call Ollama ONNX, stamp the monitor's clock as the start time, or call
  an unknown host on-premises.
- Wine, Proton and `SANDBOX-` computer names are no longer sandbox evidence, so
  consent no longer refuses Steam Proton users.
- Printer state is parsed after the queue name, and connection comes from the
  port, not from "pdf" in the name. Chassis fields read live are published as
  measured and pass the firmware placeholder filter. WSL no longer reports the
  kernel release as the Windows build or asserts WSL 1. IPMI `cr` and `nc`
  statuses are recognised.
- Linux physical core counts are summed across sockets; multi-socket Windows
  `Win32_Processor` output is parsed; unidentified CPUs have no microarchitecture
  name rather than "Unknown Intel"; Graviton process nodes come only from an
  identified generation; the lockdown mode is the active one; scheduler run
  queue depth, which read a file mainline Linux does not have, is gone.
  Interconnect die counts and inter-socket link figures are no longer guessed.
- NVLink is reported only where NVML shows an active link to the other GPU;
  pair topology otherwise comes from NVML or is unknown. Windows PCI class comes
  from the `CC_` hardware id, not the device name, and a device with no bus
  location is announced rather than keyed by its PnP path.
- Silicon: NPU vendors come from the PCI vendor id; NVMe link bandwidth is in
  megabytes, not megabits; per-CPU utilization is differenced between samples;
  RAPL counter wraps are handled; Windows NPU vendors are no longer guessed from
  names.
- Hardware advice no longer fires from unread inputs: no "replace HDD" when the
  disks were not classified, no VRAM verdict from a failed read, no "no discrete
  GPU" for an NVIDIA card, and CPU clock rules use the rated maximum.
- NVIDIA `integrated` is unread. It came from a product-name match; NVML has no
  such property.
- The Jetson clocks, power mode and swap commands run `sudo -n`, require
  `--confirm`, and record every attempt in the apply audit log.
- A failed GPU enumeration is no longer reported as `gpu.<none>`, which says the
  machine has no GPU. It is now the new domain diagnostic `gpu.<unreadable>`,
  which carries the error and says whether GPUs exist is unknown. `gpu.<none>`
  is still reported when enumeration succeeds and finds nothing.
- The memory bandwidth test reports no rate when its run took no measurable
  time, or completed no iteration, instead of `0.0` GB/s, which read as a
  stall. The example renders it as unknown.
- Windows Bluetooth peripherals are reported with state `unknown` rather than
  `paired`, since the PnP data read carries no connection or pairing state. The
  ontology publishes an unknown state as unavailable with its reason.
- The AES crypto feature is named `AES` on ARM, from the `aes` flag, and
  `AES-NI` only on x86.
- On aarch64 Linux, the `rng` flag in `/proc/cpuinfo` is reported as the RNDR
  random number instruction, matching the macOS ARM probe.
- Windows PCI devices no longer report their PnP health (`OK`) as a power
  state, and the subsystem vendor and device ids are split from `SUBSYS_` as
  Microsoft lays it out (device, then vendor); both fields held the whole
  eight digits.
- The AMD GPU's PCI address on Windows is its bus address, from the device's
  location, not its PnP instance path, so it now joins its PCI topology. On
  Linux the shader count is unread rather than filled from a utilisation file.
- Camera formats on Linux are enumerated with `VIDIOC_ENUM_FMT`; every camera
  reported `YUYV` and `MJPG`. Audio devices are enabled or not by their real
  Windows endpoint state, and unknown elsewhere instead of always enabled.
  Display HDR is unknown where it is not read, instead of always off.
- Windows turbo is reported as the boost mode the active power scheme permits
  (`powercfg`), where it was enabled unconditionally. Cache associativity from
  the WMI fallback is a way count, not the CIM enum code, and a fully
  associative cache reads as such on the native path.
- NVMe spare capacity, its threshold, controller busy time and unsafe
  shutdowns, parsed from the health log and then dropped, are published as
  `disk.{n}.nvme.*`.
- Linux NVMe drives get their SMART data. The controller was derived from
  `nvme0n1` by splitting on every `n`, which gives an empty string, and the
  drive was matched on its namespace while the collector keys on the
  controller, so no NVMe drive ever matched. Spare, threshold, busy time,
  unsafe shutdowns, critical warnings and host command counts now come from
  the `nvme smart-log` run the collector already makes.
- Windows reports whether each display supports HDR and has it on, and its
  bits per colour channel (`board.display.{n}.hdr_supported`, `hdr_enabled`,
  `bits_per_color_channel`), from the DisplayConfig advanced-colour query.
- The Windows Bluetooth radio's address is its MAC
  (`DEVPKEY_Bluetooth_RadioAddress`), not its PnP id; a peripheral with no
  address is unread rather than `00:00:00:00:00:00`.
- Windows batteries carry design and full-charge capacity, remaining energy,
  voltage, charge rate, cycle count, manufacturer, serial and chemistry from
  the `root\wmi` battery classes.
- `pci.{addr}.kernel_module` is read on Linux from the device's
  `driver/module` link, and `memory.topology.max_capacity_bytes` from SMBIOS
  type 16 (`Win32_PhysicalMemoryArray`, `dmidecode -t 16`).
- `disk.{n}.rotation_rate` is no longer a flag or a classification. Linux
  passed sysfs `queue/rotational` (0 or 1) through as the RPM, so every hard
  disk spun at 1 RPM, and macOS reported 0 RPM for anything it classified as an
  SSD.
- A further audit of the readers removed values that were never read:
  - CPU: Linux package power on its first sample was half the power limit, and
    P- and E-cluster power a fixed 60/40 split; Windows copied one ACPI thermal
    zone to every core, and Linux the package temperature; Windows and macOS
    reported since-boot utilisation as current, and Windows a fully idle core
    when no time had elapsed; the registry's nominal clock stood in for the
    current one, and CPU 0's clock was copied to every core. All are now
    unread. CPU feature flags come from CPUID where they were reported
    unsupported because the reader never checked them.
  - PCIe: a 2.5 GT/s link was classified Gen2 (the "5" test ran first), and
    the current link speed and width stood in for the maximum.
  - Disks: a failed Windows WMI query read as a machine with no disks; it is
    now reported as a failed enumeration. The drive's own SMART verdict is
    published beside the collector's inferred grade.
  - Network: Linux `is_running` tested the word "running" against a hex flags
    file and was always false; IPv4 address lists that were never filled are
    unread rather than empty; Bluetooth addresses are not
    `00:00:00:00:00:00` and a missing power state is not "off".
  - Security and boot: ASLR level, ptrace scope and module locking were
    literals on Windows and macOS and scored as hardening; a macOS
    `sandbox-exec` probe marked every Mac sandboxed, which refused consent;
    unreadable Secure Boot was `false`; Linux boot time with no uptime was
    "now"; the macOS boot mode was a compile-time constant.
  - USB: unreadable vendor and product ids were `0000`, failed Windows
    enumerations read as no devices, and 10 and 20 Gb/s were plain SuperSpeed.
  - TPM `pcr_banks` counted PCR registers, not hash banks; `lpstat`'s "not
    accepting requests" read as accepting; unparseable hwmon voltages and
    currents were 0; VA-API maximum resolution was 4K for every profile.
  - GPU `integrated` is no longer guessed from product names, process CPU on
    a first sample is not the lifetime average, ECC is not "off" when no
    controller was read, and VM guest resources are no longer reported on
    bare metal.
  - `ironmon tune` no longer classifies a machine idle when a utilisation
    reading is missing; it reports the use case as unknown and recommends
    nothing. A machine with no GPU at all can still be idle.
  - `ironmon tune` also treats a failed AI-workload or game-process probe as
    unread rather than as nothing found.
  - Process CPU for a process that started within the sampling interval is
    unavailable with a reason, not a measured null.
  - Windows traceroute finds its target in tracert's bracketed header, so it
    can report the destination reached; a timed-out hop is not a reply, and
    `<1 ms` is kept as below one millisecond rather than dropped. An SMTP
    greeting is no longer classified FTP, service names taken from the port
    table are labelled as such, a host with no ICMP reply is not "DOWN", and
    an empty port list no longer panics.
  - The agent API: macOS cores are not all `"online": true`, sub-GiB disks are
    not 0 GB in the system summary, unreadable disks are listed with their
    error instead of dropped, and service state, enablement and bandwidth
    figures are unread where they were not obtained.
  - The observability context reads PCIe generation and width, CPU vendor
    (CPUID) and interface type (sysfs) where it wrote zeros, an empty string
    and a guess from the interface name.
  - Profiles: NVIDIA DRS matches are unchecked rather than "0 of N" where the
    database was not read; NVML versions and device names are unreadable
    rather than `?` and `NVIDIA GPU {i}`; an EDID model year is not "week
    255"; the NVMe asynchronous-event bits are labelled per the spec
    (Telemetry is bit 10, not 11).
  - Jetson CUDA architecture, codename and L4T version are no longer derived
    from model-name tables, cuDNN and TensorRT versions are the version and
    not the whole dpkg line, "average" power is not the instantaneous value,
    thermal max and critical come from typed trip points, and a failed
    `ipmitool` with no IPMI hwmon device is a failed read, not no sensors.
  - The whole-CPU busy/idle split is measured over an interval on every
    platform. The first read in a process used to divide cumulative counters
    with nothing to subtract, so every `ironmon get` and `snapshot` reported
    the average since boot as current load; it now takes a second reading
    200 ms later. Linux per-core figures had the same fault and are fixed with
    it. The macOS `top` fallback takes its second sample for the same reason.
    Windows and macOS per-core figures, which were unread on a first call,
    are measured over the same interval.
  - A systemd unit shown `active (exited)` is reported exited rather than
    stopped, and an active sub-state the reader does not know is unknown
    rather than running.
  - The TUI, GUI and CLI render unread values as unknown where they drew
    them as readings: an unread core was a full red 100% bar in `ironmon cli
    cpu`, an unread GPU was "0°C | 0W", uptime was "0d 0h 0m" off Windows,
    the kernel fell back to "Windows NT", and unread gauges were drawn empty
    in the idle colour or, for the network, at a constant 30%.
  - The backend's "uptime" was the monitor's own age; it is the system's.
    One GPU failing its static query no longer drops every GPU, and a failed
    disk, process, connection, sensor or driver enumeration reads as not read
    rather than none.
  - A failed process enumeration no longer exports `ironmon_process_count 0`
    or marks the snapshot's processes sampled.
  - OS info: an unread Windows build is no version rather than "10.0.0";
    user count, uptime and boot time are unread rather than 0; macOS boot mode
    is unknown rather than UEFI, which Apple silicon does not use.
  - Crypto acceleration on Windows is read from the CPU. Every Windows machine
    used to report AES-NI, PCLMULQDQ, RDRAND and RDSEED without a read; a TPM
    RNG quality of 1000 and per-primitive throughput constants are no longer
    published as readings, and an unread flags source is not "no crypto".
  - NUMA nodes no longer report 0 CPUs as measured where the CPU list was not
    read; an undetermined cache level is not L2; the IOMMU type is not guessed
    from a kernel command line that may say `intel_iommu=off`.
  - Codec and compute tables match exact model numbers. Overlapping substrings
    gave an RTX 4070 the RTX 4090's figures and an RX 570 RDNA 3 with AV1
    encode; a GPU no rule places gets no codec rows and says so.
  - Health no longer reads "Healthy, 100/100" when checks failed to run; fleet
    scores and anomaly summaries no longer count an unreported value as 0;
    prediction ETAs are labelled as samples, which is what they count.
  - macOS no longer invents four fans; a Linux fan at full speed with no
    control is not controllable; every Mac camera is not Apple and built-in;
    the first display connector is not the primary display, nor card 0 the
    default audio device; a failed Bluetooth query is not paired.
  - DMA engine type is detected (a path bug meant it never was), the DRM boot
    GPU comes from `boot_vga`, systemd sessions and services are not counted
    as containers, an unreadable interrupt affinity is not "all CPUs,
    balanced", and unread kernel parameters do not count as non-recommended.

- The whole-CPU user/system/idle split on Linux is the kernel's own aggregate
  `cpu` line from `/proc/stat`. It was the mean over every online core, so a
  core missing from `/proc/stat` added nothing to the sum and one to the
  divisor; and with no ticks read at all it answered 100% idle. That case is now
  an error, and on Windows `GetSystemTimes` reporting no CPU time is too, where
  it used to report 0% busy.
- macOS network interfaces no longer report transmit drops of zero. Darwin's
  `if_data` has no output-drop counter, so `tx_drops` is now `Option` and
  `None` there, `total_drops()` is `None` unless both directions are counted,
  and the observability `dropped` figure follows. An interface whose link record
  carried no statistics is left out instead of listed as never having moved a
  byte.
- Process listings no longer report figures for processes nobody read. On
  Linux a `/proc/<pid>/stat` field that did not parse became 0 CPU time, 0
  threads or a start at boot, and an unreadable `statm` a resident size of 0;
  such a process is now left out, as one that vanished mid-read already was. On
  Windows a process that exited between the snapshot and the process table was
  listed using no memory and no CPU; a handle whose `GetProcessTimes` was
  refused now takes its CPU times from the process table. `private_bytes` is
  `Option`, `None` on Linux and macOS, where it is not read and was 0.
- macOS process CPU time is converted from mach time. `pti_total_user` and
  `pti_total_system` are nanoseconds on Intel and 24 MHz timebase ticks on
  Apple silicon, and were read as microseconds, so CPU time and the first-sample
  CPU percentage were about 1000 or 24 times too large. The PID buffer passed to
  `proc_listpids` is now described by its real size; it was declared four
  times larger than its allocation.
- Windows temperature sensors no longer carry invented thresholds. Every
  OpenHardwareMonitor, LibreHardwareMonitor and thermal-zone counter sensor
  reported a maximum of 95 or 100 °C and a critical point of 105 °C, whatever
  the part; those are now `None`, and an ACPI thermal zone reports the
  firmware's own `CriticalTripPoint`.
- A ping that got no reply reports no round-trip time rather than 0 ms, the
  fastest possible. `rtt_min_ms`, `rtt_avg_ms` and `rtt_max_ms` are `Option`; a
  statistics line counts as recognised only if its sent and received counts
  parse, where an unparsed count used to become 0 received and an unreachable
  verdict; and loss is computed from those counts. Windows's 0 ms average for a
  sub-millisecond reply is kept instead of being replaced by its `time<1ms`
  upper bound.
- Jetson engine clocks are reported in MHz. debugfs `clk_rate` is in Hz and
  was divided by 1000, so `ironmon engines` showed a 1.0368 GHz NVENC clock as
  1036800 MHz; `current` is `None` rather than 0 when `clk_rate` is unreadable.
- Captured packets carry the length the capture tool printed, or none. tshark
  and tcpdump lines without one read 0, and every WinDump packet read 0 although
  WinDump prints tcpdump's `length N`. A capture's `total_bytes` is `None`
  unless every packet's length was read.
- CPU cache totals are totals. `cpu.cache.l1d` says "across all cores", and on
  Linux it was cpu0's L1 alone -- 48 KiB on a 12-core part with 576 KiB -- because
  only `cpu0/cache` was read; L1i and L2 likewise. Every CPU's caches are now
  read and a shared cache counted once. macOS publishes one size per level, so
  its totals are unavailable rather than one core's figure, and a total is
  unavailable wherever any cache at the level has no size. `size_kb` and the
  four totals are `Option`.
- An unread logical core count is no longer the physical one. Every platform
  filled a missing `siblings` line or `NumberOfLogicalProcessors` with the
  physical count, so SMT read as off. The microarch counts and `smt_enabled`
  are `Option`, replacing the 0 every reader had to know meant "not read".
- PCI devices off Linux no longer claim to lack SR-IOV. Windows and macOS
  listings reported `sriov_capable: false` and zero virtual functions for every
  device without reading either; both are `Option` and `None` there. `numa_node`
  is `Option` too, replacing Linux's -1 for "no affinity".
- CPU virtualization capabilities report only what CPUID was asked. EPT/NPT,
  IOMMU, SR-IOV and nested virtualization were `false` on every machine from no
  check, and are `None`; on Arm, EL2 support was asserted because "ARMv8 always
  has EL2", which the architecture does not promise, and the capability is now
  reported as not read.
- Distributed-training detection reports what the environment says. An unset
  `LOCAL_RANK` read as GPU 0 and an unnamed backend as NCCL; a `TF_CONFIG` job
  was a world of one process at rank 0 without its JSON being read, and now
  takes its world size from the cluster it lists.
- IPMI: a sensor `ipmitool` prints as `na` has no value, where it read 0; the
  hwmon fallback reports sensor status as unknown rather than OK; a DCMI power
  reading with no instantaneous figure is an error rather than 0 W; and a
  failing `ipmitool` is reported as failing. A remote BMC password is passed
  to `ipmitool` through `IPMI_PASSWORD` and `-E`, not as `-P <password>`,
  where any local user could read it from the process list.
- Thermal zones: a zone or trip point whose temperature was not read has none,
  where it read 0 C. Windows ACPI trip points the firmware leaves at zero are
  left out rather than listed as a 0 C critical threshold.
- Firmware risk scores are `None` for an entry with no known age, where it
  scored 0 -- the lowest risk -- from no evidence; the aggregate score is
  `None` unless every entry was scored.
- Fleet health: a host that has never reported, or has no metrics, is unscored
  where it scored 50, and the fleet's score is `None` while any host is
  unscored -- an empty fleet scored 100. Tag-group CPU and memory averages
  divide by the hosts that reported, not by every host in the group.
- GPU PCI addresses are parsed. The AMD and Intel readers looked for a
  seven-character `domain:bus` part after splitting on `:`, which cannot
  exist, so `pci_info` failed on every device; NVIDIA reported function 0 for
  every device and now takes the function from NVML's bus id.
- PCIe link widths that sysfs did not give are `None` rather than 0, which was
  also the kernel's value for a link that is down. A device with an unread
  maximum width could never look downgraded, and one with an unread current
  width always did; `is_downgraded` now needs both widths to say no, and
  either a narrower or a slower link to say yes. `numa_node` is `Option`,
  replacing -1.
- The capability catalogue lists macOS GPUs as partial (enumerated through
  `system_profiler`; live figures need `powermetrics` and root), agreeing with
  the README, which CI checks.
- Network silicon bandwidth and packet rate are `None` where no rate was
  measured. Linux reported 0 MB/s on every interface and a packet counter
  since boot as packets per second; macOS wrote cumulative bytes into the
  bandwidth fields. Windows keeps its WMI per-second counters.
- CPU idle states whose latency, entry count or residency sysfs did not give
  report `None` for it, where they read 0.
- A `/proc/pressure` file whose "some" line does not parse is skipped rather
  than reported as zero pressure.
- RAID arrays from `/proc/mdstat`: the active count no longer includes failed
  and spare members, spares are counted (they were always 0), the `[n/m]`
  wanted and working counts are read, and size is `None` when no blocks line
  was read.
- GPU topology: NUMA node, PCIe generation, width, speed and bandwidth are
  `None` when sysfs did not give them, replacing -1 and zeros. NVLink and
  xGMI per-link bandwidths are `None` rather than fixed 25 and 23 GB/s
  constants that ignored the generation; a GPU pair with no NUMA affinity
  read 0 GB/s. Whether all GPUs share a NUMA node is `None` unless every
  node was read.
- Memory topology: a failed DIMM enumeration (typically `dmidecode` without
  root) is an error rather than an analysis of zero modules. Maximum capacity
  is `None` -- it was a per-slot guess; the Windows slot count is `None`, since
  `Win32_PhysicalMemory` lists installed modules only; channel count is read
  from locator names or `None`, not guessed from the module count; and the
  efficiency score is `None` when its inputs were not read.
- RAPL domains whose directory suffix does not parse are skipped rather than
  attributed to socket 0.
- Chiplet topology comes from the model table only on a match. An unlisted
  AMD part was given one CCD, one IOD and 16 GB/s, and an unlisted Apple chip
  100 GB/s. The Apple unified-memory figures are corrected to Apple's
  published numbers -- a base M1 read 200 GB/s (68.25), an M4 Pro 400 (273)
  -- variants no longer match their base chip's entry, and the M3 and M4 Max,
  sold at two bandwidths the name does not distinguish, have none. The AMD
  table matched "ZEN 5" inside every "RYZEN 5" and Threadripper PRO's "PRO 7"
  inside laptop names such as "Ryzen 7 PRO 7840U", and gave monolithic APUs
  (5600G, 5700G) the chiplet layout of the parts that share their numbers.
- `MemoryMonitor` reports what each platform read. A failed
  `GlobalMemoryStatusEx`, `vm_stat` or missing `MemTotal` is an error rather
  than a monitor of zeros scored 75 (healthy); fields a platform does not
  provide (Windows free, cached and buffers) are `None` rather than 0 or
  available memory relabelled as free; Linux no longer substitutes `MemFree`
  for a missing `MemAvailable`; usage, pressure and health are `None` when
  their inputs were not read; zram and swap-device fields that did not parse
  are `None`; macOS no longer appends a duplicate swap device on every
  refresh. The zero-filled `Default` is removed.
- Process CPU is `None` on a first sample when the process's age is unknown or
  not yet positive. Linux and Windows divided by an assumed one second, macOS
  did the same for a process started within the current second, and a Windows
  process with no creation time read 0%. The next sample's delta fills it in.
  Category and summary totals are `None` while any member is unknown; the CLI,
  TUI and GUI show `--`. The time-series database moves to version 7, since a
  version-6 row holds those figures.
- The AI system summary's GPU, process, GPU-process, network-interface and
  disk counts are `None` when the enumeration was not available or failed,
  where they defaulted to 0 -- "this machine has none".
- CPU online state is `None` where it was not read: Windows and macOS reported
  every CPU online without asking, and Linux read an unreadable `online` file
  as online. A CPU with no `online` file is still online, as the kernel
  defines it.
- Interconnect: total bandwidth is `None` when no link carries a figure (it
  was 0.0), the socket count is `None` where it was not read (Windows assumed
  1, macOS always 1), and Apple's link no longer carries an invented 20 ns
  latency.
- AI backend context lengths are `None`: nothing reads them from the backend,
  and the per-provider constants -- 4096 for any local runtime -- described no
  particular model.
- Codec, OS-fingerprint and maintenance-alert confidences are named per-rule
  constants, documented as such rather than as measured probabilities; the GPU
  clock-degradation alert reports the threshold it compared against, where it
  reported 0.
- RAM usage is `None` when no RAM total was read, where it was 0%: in the AI
  summary and backend state, the CLI, the GUI's quick-look, cards, memory tab
  and history, and the system summary. The memory chart skips the sample
  rather than drawing idle memory, and the health report skips the check.
  The GUI's CPU reading is likewise `None` before the first sample (it read
  0%, and fed the alerts and history), and its load average is `None` where
  the OS has none (Windows), where it showed a load of 0.
- A pipeline snapshot whose clock could not be read has no `collected_at`,
  where it was 0 (1970). The fleet store builds no rows from it rather than
  recording them at the epoch, and freshness checks treat it as stale.
- The TUI's CPU and memory figures are `None` before the first sample, where
  they read 0 threads, 0% and 0 B; the header, gauges, bars and memory tab show
  `--`, and an unread sample adds nothing to the history graphs.
- Hardware age is `None` when no CPU or GPU model matched a release-year table,
  where it was guessed from core count and drive type (1 to 7 years, at 0.3
  confidence). The matched-rule confidences are named constants.
- Memory latency is `None` for a generation the table does not list (GDDR,
  unknown), where 70 ns stood in for all of them.
- A macOS socket bound to `*` has no local or remote port (`None`), where it
  read as port 0.
- GUI histories start empty and fill as samples arrive. Every chart was
  pre-filled with a minute of zeros, drawn as measured idle; a sparkline with
  no sample shows `-`, the vmstat rates `--`. A GPU reporting no utilization
  no longer shrinks its own chart, and a core with neither user nor system
  time read adds no sample rather than 0%.
- The GUI's OS guess reads "(heuristic match)": the percentage it showed was
  the matching rule's fixed constant, not a measured confidence.
- The AI memory tool's `usage_percent` is null when no RAM total was read,
  where it was 0.
- `ProcessMemory` figures are `Option`: VmSize and VmSwap that were not read
  are `None` (they were 0), `memory_percent` is `None` without a RAM total,
  `shared` and `private` are `None` (no reader produces them; `private` was a
  copy of RSS), and macOS swap is `None` (`ps` does not report it). A Windows
  or macOS row whose pid or RSS does not parse is skipped, where it was
  ranked as pid 0 with 0 bytes.
- Codec compute estimates are `None` for an unknown NVIDIA generation or an
  Apple GPU without a tier, where 5.0 and 2.6 TFLOPS stood in; the total is
  `None` unless every device has a figure.
- Codec compute capability for an unknown NVIDIA generation has no CUDA
  version, tensor-core or ray-tracing figure (`None`), where it claimed CUDA
  6.0 and neither feature. Apple GPUs no longer report the Neural Engine as
  tensor cores: M1-M4 report none, later parts are not guessed, and ray
  tracing is known for M1-M4 only. Pascal FP16 throughput is `None`, where it
  read 0.
- A failed AMD or Intel sysfs enumeration on Linux is an error when the
  legacy reader then finds nothing, where it read as "no GPU". "No devices"
  from sysfs is still absence.
- A failed Apple GPU enumeration is an error from `auto_detect`, as an NVIDIA
  one is, where it was discarded and read as "no GPU".
- `GpuCollection::auto_detect` runs every vendor even when one fails, records
  each failure (`detection_failures()`), and is an error only when no GPU was
  found and a vendor failed. One vendor's error used to discard every GPU
  already found.
- Fans: an unreadable RPM, PWM or cooling state is `None`, where it read 0
  (a stopped fan). Speeds are no longer invented from an assumed 5000 RPM
  maximum or from Windows' ActiveCooling flag (100%/0%), and fan profiles
  are reported only when read. `Snapshot.fans` is `None` when the fan query
  failed, rather than an empty map or a failed snapshot.
- Process tree CPU is `None` (nothing computed it; it read 0% everywhere);
  memory and parent pid are `None` where not read, so an unparseable parent
  no longer files a process under pid 0. A per-process `/proc` field that
  does not parse fails that process rather than reading 0.
- Linux `/proc` parsing: a malformed SwapTotal/SwapFree, load average or CPU
  tick line is skipped rather than read as 0; cached memory is reported only
  when both Cached and SReclaimable were read; LFB is unavailable rather than
  0. An unreadable cgroup `cpu.stat` is `None`, where it read as zero usage
  and no throttling.
- A Windows ATA drive with unreadable SMART sector counters is no longer
  graded Healthy; it falls back to Windows' own health status, or Unknown.
- Health scores are `None` for an Unknown check, where they scored 0 (the
  worst grade), and the system score averages only checks that scored.
  Observability context CPU count, memory and disk size are `None` where not
  read.
- A failed Win32_VideoController query is an AMD/Intel detection failure, not
  "no GPU"; an unread GPU perf-counter memory figure is `None`, not 0 bytes.
- Peak memory bandwidth is `None` for an unknown memory generation (it
  assumed a 64-bit bus); desktop and server cooling headroom is Unknown
  rather than an assumed "Ample", and its score `None` rather than 50. CPU
  and GPU TDP from the name tables are `None` for an unlisted model, where
  65 W and 100 W were guessed, and the total is `None` unless both are known.
- Silicon: an unreadable Linux CPU count is an error (it was 1), Apple
  efficiency and performance core counts are `None` when sysctl fails (they
  were 0), and so is the macOS logical CPU count.
- Hardware-analysis bottleneck and workload confidences, and the power
  profile's confidence, are named per-rule constants documented as such
  rather than as measured probabilities. Values are unchanged.
- Power profile: an unread CPU governor is `None`, where an empty
  `scaling_governor` read as Powersave; boost and energy-performance
  preference are `None` where unread, and the boost file is read the way
  the kernel defines it (`boost` 1 = on, `no_turbo` 1 = off; both 0 and 1
  used to read as on). With nothing read, the inferred profile is Unknown
  and its confidence, wattages and efficiency score are `None`, where the
  per-class table answered anyway.
- Hardware classification confidence is built from named rule constants
  documented as such, not as a measured probability. Values are unchanged.
- A Linux cooling device whose type cannot be read is skipped, where it was
  labelled a fan. cgroup v2 CPU and memory readings are `None` when cpu.max,
  cpu.weight, memory.current, memory.max or memory.stat cannot be read,
  where quota -1, period 100000, weight 100 and zeros stood in; swap and
  OOM figures are `None` without swap accounting, and memory usage percent
  is `None` with no limit, where it read 0%.
- A machine nothing was read from is classified Unknown with no
  classification confidence, performance score or performance tier, where
  it was a Desktop at 0.5.
- Power source on macOS is known only from pmset's "drawing from" line: a
  failed run or other output is unknown, where it read as "on battery" (in
  both the power profile and the power-supply listing). The Linux power
  profile comes from power-profiles-daemon or the firmware platform
  profile, not from the CPU governor (any unrecognised governor read as
  Balanced); with neither it is Unknown.
- cgroup v2 CPU shares and per-CPU usage are `None` (no v1 reader exists;
  they were 0 and empty), and effective CPUs is `None` for an unlimited
  quota, where it was 0. The process-tree and container cgroup readers
  report a literal "max" as unlimited rather than as unread.
- The cgroup overview's total memory limit and total effective CPUs are
  `None` when no container's value was read (or the sum overflows), where
  they summed unread and unlimited containers as 0. Unlimited memory limits
  are left out of the total.
- GPU detection records a device that fails to open and keeps reading the
  rest. NVIDIA aborted the vendor at the first bad device; AMD and Intel on
  Linux dropped it silently, and on Windows aborted at the first bad
  controller. An unreadable /sys/class/drm is an error, where it read as no
  GPUs.
- cgroup v1 hosts report that v1 is not read, where the scan returned an
  empty list that read as no cgroups and no containers.
- Motherboard sensors: Windows ACPI thermal zones and macOS battery and SoC
  sensors report no max or critical threshold, where each carried an assumed
  one (90/105, 45/55, 100/110 C); macOS fans report no max RPM, where it was
  6200. Linux PCIe generation is matched from the exact transfer rate: 2.5
  GT/s read as PCIe 2.0 and 16 GT/s as PCIe 5.0, and an unrecognised rate is
  `None`. An unparseable PCI class is `None`, not "Unclassified"; an empty
  macOS USB vendor or product id is `None`.
- `KernelModule.size_bytes` and `instances` are `Option`. Windows drivers
  report neither (they were 0 and 1), and an unparseable Linux or macOS
  figure is `None`, where it was 0.
- The Windows CPU temperature falls back only to an ACPI thermal zone whose
  name says CPU. It took the first valid zone, which may sit on the chassis
  or chipset, and reported it as `thermal.cpu.temperature`.
- `NetworkPortInfo.connected` is `Option<bool>`, `None` when the link state
  was not read. Windows read it from `IPEnabled`, an IP-configuration flag
  the query already filtered on, so every port was connected; it now comes
  from `Win32_NetworkAdapter.NetConnectionStatus`. macOS marked every port
  connected if any interface was active; it now reads that port's own
  interface. Linux reported an unreadable or `unknown` operstate as down.
- Motherboard `DriverInfo.version` is `Option<String>`: an unread Windows
  driver version was "Unknown", and an empty sysfs or kextstat version was
  an empty string or "unknown". The `get_driver_info` tool reports `null`.
- Motherboard `FanInfo.controllable` is `Option<bool>`. Windows and macOS
  never read it and reported `false`; Linux reported an unreadable
  `pwm<N>_enable` as not controllable. A missing control file still reads
  as not controllable. The `get_fan_speeds` tool reports `null` when unknown.
- Linux SATA disks report their own ATA link speed and port, read from the
  disk's sysfs path. Every disk was given the speed of ATA link 1, and a disk
  not behind libata (USB, virtio) now has no SATA speed.
- Motherboard `SystemInfo.os_version` is `Option<String>`: an unread
  version was "Unknown" on Linux and Windows and empty on macOS. The
  observability `SystemIdentity` hostname, OS version and kernel version are
  `Option` too, where they were "unknown" or empty, as is
  `MinimalContext.hostname`. The AI tool's `os_version` is `null` when unread.
- macOS fans are read only from the `FanActualSpeed` key. Any key containing
  "Fan" counted, so `FanCount` and similar became fans spinning at that
  number. A stopped fan reports 0 RPM, where it was `None`.
- Windows motherboard temperature sensors, fans and driver versions return
  an error when every source failed, where a failed WMI connection or query
  returned an empty list that read as "none on this machine". A partial
  result from the sources that answered is still returned.
- The AI sensor tools (`get_motherboard_sensors`, `get_system_temperatures`,
  `get_fan_speeds`, `get_voltage_rails`) return `{<key>: [...], errors: [...]}`
  instead of a bare array. A source that failed to read is listed under
  `errors` with its message, where it was skipped and could leave `[]`.
- Power supplies and batteries:
  - macOS: battery charge was read from the first digit on the line, the
    "0" in "InternalBattery-0", so it was always 0%. The header line could
    be taken for the battery, "discharging" read as charging, and the time
    remaining was never parsed. While charging, pmset's time remaining is now
    the time to full. A failed `pmset` is an error, not an empty list.
  - Linux: sysfs `time_to_empty_avg` and `time_to_full_avg` are seconds and
    were stored as minutes, 60 times too large. A capacity above 100% is
    withheld rather than clamped. `online` other than 0 or 1 is unread. A
    missing `/sys/class/power_supply` is an error.
  - Windows: `BatteryFullLifeTime` (how long a full battery lasts) was
    reported as time to full; it is no longer. Battery flag 255 (unknown)
    is no longer reported as discharging, and a failed
    `GetSystemPowerStatus` is an error.
  - A battery's `online` is no longer a constant `true` on macOS and
    Windows. `PowerSupplyInfo.status`/`health`, `PowerSummary`
    battery status/health and `BatteryInfo.state`/`health` are `Option`.
    `BatteryMonitor` returns an error when enumeration fails, where it
    reported no batteries.
- Linux power profile `on_ac_power` is true when any mains supply is online.
  The last supply read decided it, so an unplugged USB-C port could hide a
  plugged one, and an `online` value other than 0 or 1 read as off AC.
- Memory topology: `MemoryAnalysis.ecc_active` is `Option<bool>` and is
  false only when every populated module was read as non-ECC. No enumerated
  module gives no total capacity or slot count, where both were 0. A size
  with an unrecognised unit is unread, where `16 GiB` read as 16 bytes.
  SMBIOS placeholders ("Not Specified", "To Be Filled By O.E.M.") are not
  kept as manufacturer, part or serial. Unparseable Windows or macOS output
  is an error, where it was an empty list or a module with no fields.
- Linux thermal zones: `enabled`, `policy`, `available_policies`,
  `passive_active` and the overview's `hottest_zone` are `Option`. A missing
  mode file read as enabled, and an unread trip point compared below any
  temperature, so it reported passive cooling. A missing `/sys/class/thermal`
  is an error, not an empty overview.
- Firmware inventory: entry `vendor`, `version`, `date` and `updateable`, and
  the system vendor, product and serial, are `Option`. `updateable` was a
  constant per source (`true` for BIOS and microcode, `false` for storage
  and NICs), and a missing fwupd flags array read as not updatable. The
  ontology gives each unread firmware value its own reason.
- SMART and disks:
  - The Windows disk monitor keyed each drive by its position in the
    enumeration rather than its `PhysicalDriveN` number. Windows lists drives
    out of order (3, 1, 2, 0 on the test machine), so per-drive lookups could
    reach another drive.
  - SMART attribute `threshold` is `Option` in both SMART structs; ATA
    attributes read without one reported 0. A Linux smartctl attribute with
    a missing field is skipped, where its gaps became 0 and fed wear.
  - Linux media type is SSD only for rotational 0 and HDD only for 1; an
    unreadable value read as HDD. Windows no longer guesses SSD from the model
    name. An unreadable Linux size is unread, not 0 bytes.
  - Windows uncorrectable errors are not summed from one counter alone.
    `FilesystemInfo.read_only` is `Option`; Windows never read it. Failed
    Windows WMI disk and filesystem queries are errors, not empty lists.
- GUI sizing:
  - On macOS the window opens within the screen's visible frame (less the menu
    bar and Dock), read from AppKit along with the title bar height. It opened
    at 1400x900 points, taller than a 13-inch MacBook's screen.
  - The default UI scale comes from the display's physical pixel density, so a
    point is about 1/96 inch, held between 1 and 1.5. The OS scale alone left
    points smaller than that: about 1/128 inch on a 13-inch MacBook, where body
    text was too small to read, and 1/109 inch on a 34-inch 3440x1440 panel at
    Windows 100%. The density is read from GDI on Windows and CoreGraphics on
    macOS. Linux, or a size outside 50-600 ppi, keeps the OS scale.
  - Cmd/Ctrl with `=`, `-` and `0` change the scale. Only a scale that differs
    from the display's default is remembered, so the default follows the app
    to another screen.
  - Overview charts grow, up to twice their natural height, to fill a window
    taller than they need, instead of leaving the bottom empty.
  - The threshold legend spaces items by their drawn width. A fixed 90-point
    step let the bold labels overlap.
- Apple silicon GPUs appear under Accelerators. Static GPU descriptors were
  taken from a full snapshot, which also needs every GPU's dynamic sample, and
  Apple's comes from `powermetrics`, which needs root. So a non-root GUI or TUI
  listed no accelerators. Descriptors now come from the static query, and the
  TUI keeps a failed device's dynamic slot instead of blanking all.
- Apple silicon SoC parts are read without root, in `silicon::apple`:
  - GPU live figures come from IOKit's `PerformanceStatistics` for the GPU's
    `IOAccelerator`: utilization (`Device Utilization %`), renderer and tiler
    activity, and the unified memory in use. They came only from
    `powermetrics`, so without root the GPU had no live figure. Clock and power
    still need `powermetrics` and stay unread.
  - The Neural Engine is listed from IOKit (`H11ANEIn`), in the TUI and now
    the GUI's Accelerators tab. It was built from the `powermetrics` sample, so
    without root it was not listed at all. An empty lookup is an error, not
    "no Neural Engine": every Apple silicon chip has one.
  - The CPU's core types come from `hw.perflevelN.*`: name, core and thread
    counts, and L2 size and sharing. The GUI's CPU tab lists them with the chip
    name.
  - Unified memory is one on-package module. `system_profiler` lists no slots
    on Apple silicon, only the package's size, type and maker, and the parser
    read only slots, so the memory went unreported. The new
    `FormFactor::OnPackage` claims no slot or channel count. The GUI's Memory
    tab shows its size, type and maker.
  - The GUI shows an Apple GPU's memory as unified memory in use, not as
    "VRAM used/-", and shows its GPU core count.
  - `tests/macos_readers.rs` checks each reader against the raw `ioreg`,
    `sysctl` and `system_profiler` output on the macOS runner. The parsers were
    written from captured output, without a Mac.
- `silicon::query_npus` replaces the TUI's private copy. Where no reader
  exists, it returns an error, not an empty list.
- `tests/partial_correction.rs` gains a `JUDGED` list: matches traced to every
  constructor and found sound, each with its reason. The seven network structs
  moved there from the untriaged `BASELINE`. The `BASELINE` is now empty:
  every struct it listed was either fixed or traced and moved to `JUDGED`.
- Live Apple Silicon CPU, GPU and ANE figures are refused with their reason
  (`powermetrics` requires root, and IronMonitor does not elevate itself)
  instead of failing with a bare "file not found" on macOS and reading as zeros
  elsewhere. The reader parsed a plist that only an uncalled `sudo powermetrics`
  launcher would have written, and filled every missing key with 0 MHz, 0% or
  core 0; the launcher, the parser and the `plist` dependency are removed. A
  new scan, `tests/no_self_elevation.rs`, fails if any reader outside the
  `jetson-utils` admin commands spawns `sudo`.
- README and ROADMAP describe macOS as it now is: Apple GPUs are listed from
  `system_profiler` with live figures unavailable, and the TUI and GUI draw
  macOS CPU and memory from the real readers.

- Data labels in the GUI are bold and legible. egui's only bundled proportional
  font is Ubuntu Light and it has no bold, so chart scales, min/max, card titles,
  QuickLook values and legend ranges were drawn thin at 9-10 px, several in the
  dimmest text colour. They are now Noto Sans Bold (SIL OFL, bundled under
  `assets/fonts/`) at 11 px or more, and so are the Overview's status, CPU-time,
  VMstat and drive readings and the status bar.
- Reading colours stay readable on the Light theme. Threshold colours were drawn
  unchanged on white, so a healthy value was neon green at 1.5:1 contrast. A
  colour below 4.5:1 is now blended toward the theme's text colour just far
  enough to reach it, keeping its hue; dark themes are unchanged.

- Open the GUI inside the Windows work area. The window was clamped to 92% of
  the whole screen, so on a 13" laptop (1920x1080 at 150%, 1280x720 logical) it
  was taller than the room above the taskbar and the status bar opened beneath
  it. The Overview autofit grows the window toward the same limit, and a
  clamped window is centred in the work area rather than cascaded off it.

- TPM, engine and process readers no longer publish values they did not read.
  A Windows TPM whose enabled or activated flag was absent was "disabled"; a
  Linux TPM without `tpm_version_major` was guessed from its device node; the
  Linux algorithm list was the standard TPM 2.0 list when no PCR bank existed;
  an engine whose enable count was unread was "offline"; Windows processes were
  all "running" with GPU memory of 0; and Jetson GPU memory whose size failed to
  parse counted as 0. These are unknown now. Tuning verification also no longer
  decides a verdict from a window where most reads failed.

### Changed

- Keep the tab strip on one row down to a 1264 px window, the width a 1280 px
  laptop panel leaves, by tightening tab padding and the space reserved for the
  host label. It previously wrapped to a second row below 1400 px.
- Overview charts shrink toward half their natural height when the window is
  too short for them, and return to full height when it is not, so large
  monitors keep the existing chart dimensions. The scale is measured from the
  previous frame rather than estimated, and the autofit still sizes the window
  for full-height charts.
- On Overview windows at least 1060 px wide, network download and upload share
  the CPU and memory chart row instead of a separate section. Section spacing is
  tighter. Together these take the Overview from 1058 px to 869 px tall at
  1264 px wide on a three-GPU desktop.

## [7.0.18] - 2026-10-02

### Fixed

- Show Overview drive labels once when the disk name already matches its mount
  point (for example, C:\), while retaining distinct hardware model names.

## [7.0.17] - 2026-10-02

### Changed

- Fit Overview disks side by side into one horizontal row using equal-width
  summaries, compact usage bars and truncated labels with complete hover details.
- Preserve existing chat/chart dimensions and unavailable storage states.

## [7.0.16] - 2026-10-02

### Added

- Overview disk/volume capacity, used and free space, and space-used percentage
  bars, using background snapshots without shrinking existing charts or chat.
- Explicit unavailable storage readings, binary capacity units, measured I/O rates
  where supplied, and headless layout and monochrome regression coverage.

## [7.0.15] - 2026-10-02

### Added

- MLX-LM backend configuration, local-server discovery, and AI-page selection for
  Apple silicon macOS, using port 8082 to avoid the IronWorks default port.
- MLX model listing, native OpenAI-format monitoring tool calls, and the server's
  `default_model` startup alias for automatic CLI/TUI configuration.
- MLX HTTP integration tests and macOS setup documentation.

## [7.0.14] - 2026-10-02

### Fixed

- Recover from an empty Ollama assistant response with one bounded retry,
  preserving tool availability, conversation, and existing monitoring evidence.
- Discover supported thinking controls for thinking-only replies and enlarge the
  retry output budget without exceeding the existing deadline or round limit.
- Remove Ollama thinking text from tool-call history and report the selected model
  and completion reason when empty responses persist.
- Cover Gemma-style replies, named thinking levels, missing metadata, and repeated
  empty responses through the real HTTP agent tool loop.

## [7.0.13] - 2026-10-02

### Fixed

- Connect macOS GUI Overview and CPU/Memory pages to the real macOS readers.
- Keep detected accelerator hardware visible when live telemetry fails, preserve
  device slots, and show unknown readings rather than stale values or zeros.
- Enumerate Apple GPUs from actual display records and retain unknown core counts.
- Respect the monochrome palette in the dark chat composer without changing layout.

### Added

- OS version, OS build, and hardware model in `imon status`.
- Native macOS regression coverage for GUI data collection and status output.

## [7.0.12] - 2026-10-02

### Changed

- Vertically center the chat input text and placeholder to align with Send in
  the middle of the shared chat/search box.

## [7.0.11] - 2026-10-02

### Changed

- Add a subtle slate outline to the shared chat box and remove vertical padding
  so its single-line height matches the 32-pixel Send button.
- Increase the Overview CPU/MEM/SWAP/LOAD summary row from 32 to 48 pixels and
  its bar thickness from 8 to 16 pixels.

## [7.0.10] - 2026-10-02

### Changed

- Refine only the shared chat/search box with a dark rounded surface, a frameless
  input, and compact dark Send/Cancel buttons. Preserve its centered two-thirds
  width and reserve a full-width page row so subsequent content retains its size.

## [7.0.9] - 2026-10-02

### Changed

- Put Send (or Cancel while processing) on the right of the shared chat/search
  input, removing the separate controls row. Show missing-model status in the
  placeholder and keyboard help in a tooltip.
- Reserve Shift+Enter for inserting a newline; plain Enter sends the message.

## [7.0.8] - 2026-10-02

### Changed

- Remove the "Ask IronMonitor" heading and its spacing from the shared Overview
  and AI chat/search box to reduce its vertical height.

## [7.0.7] - 2026-10-02

### Changed

- Center the shared Overview and AI chat/search box at two-thirds of the available
  page width. Use a dark background and readable input text across color themes.

## [7.0.6] - 2026-10-02

### Changed

- Cap the shared Overview and AI chat/search box at 520 pixels wide, including
  padding, while allowing it to shrink to fit narrow windows.

## [7.0.5] - 2026-10-02

### Changed

- Remove the accent outline around the shared Overview and AI chat/search bar.

## [7.0.4] - 2026-10-01

### Changed

- Make the shared Overview and AI chat composer compact: reduce the input height
  from 72 to 32 pixels and tighten padding, typography, and the Send button.
  Keep its top placement, shared conversation, and Shift+Enter multiline input.

## [7.0.3] - 2026-10-01

### Fixed

- Pass recent successful GUI exchanges into the agent so follow-ups such as
  "What is that?" retain their referent. Context is capped at six exchanges and
  16 KiB; failed exchanges are omitted and Clear removes the shared context.
- Explain explicit conversational clarifications without advertising monitoring
  tools. Current measurement questions retain fresh, validated tool calls.
  Include Microsoft reference knowledge for Windows Memory Compression, separate
  from live observations, for small models unfamiliar with the term.

### Changed

- Enlarge the shared chat input to a multiline composer and pin it above the
  scrolling content on both the AI and Overview pages. Enter sends; Shift+Enter
  inserts a newline. Both entry points share the draft and conversation.

## [7.0.2] - 2026-10-01

### Fixed

- Ollama read-only calls returned as exact JSON text now use the normal tool
  dispatcher, including the `parameters` spelling used by some local models.
  Canonical integer strings in declared integer fields are converted before
  normal schema validation. Calls remain bounded and cannot invoke writes.
- Ollama gets a final-answer boundary for repeated requests. Schema errors
  include correction details, and an answer after only failed tool calls is
  withheld instead of presenting invented monitoring output.
- Guide RAM-ranking questions to the top-memory tool and supply a preformatted
  MiB value so local models can quote the measurement without converting units.
- Render simple RAM-leader answers from the successful model-requested ranking
  result, preventing local models from inventing additional unit conversions.
- Preserve the endpoint probe concurrency cap using MSRV-compatible atomics,
  and bound CI test concurrency to avoid provider fixture startup timeouts.

### Changed

- Replace the README banner with the supplied IronMonitor/IMON artwork.

## [7.0.1] - 2026-10-01

### Changed

- Rename the Cargo package from `iron-monitor` to `ironmonitor` and the Rust
  library from `ironmonlib` to `ironmonitor`. Library consumers must update their
  imports. The `ironmon`, `imon`, and `amon` commands retain their names.
  Update installation examples and CI package discovery.

### Added

- A live summary on the existing GUI System page: OS uptime, CPU model and
  utilization, accelerator names, RAM and swap usage, and process count, using
  the shared collector without additional hardware queries on the UI thread.

## [7.0.0] - 2026-09-30

### Added

- Ten bounded tools for snapshots, collector health, metric history, monitoring
  events, processes, connections, endpoint checks, schema discovery, services
  and OS events. The catalogue has 62 tools; the built-in agent uses a 51-tool
  read-only allowlist.
- Native model-directed tool loops for OpenAI Responses, Anthropic Messages,
  Ollama chat and compatible Chat Completions, with cancellation, strict argument
  validation, deadlines and bounded worker queues, results and conversations.
- Background GUI AI activity and cancellation, plus manual diagnostic tools.
- Shared dark palettes across GUI tabs, Dark Monochrome and VS Code-inspired
  themes, a compact header and reusable chart storage.
- Formatted UTC observation timestamps derived from original sample times and
  explicit notices when a backend reaches its output token limit.

### Fixed

- MCP resource reads use the registered tool catalogue and return explicit
  unavailable/error results. Interactive AI aliases exit cleanly at EOF.
- IronWorks readiness checks validate model-list shape; empty completions are
  rejected. Exact read-only JSON calls pass through normal schema checks, and
  repeated calls reach a final-answer boundary without further execution.
- Unexecuted tool-call text is rejected rather than reported as a successful
  monitoring answer. Live answers bypass the old question-only cache.

- The GUI hostname and settings controls occupy a separate row above the tabs,
  preventing the hostname from overlapping the AI button. Navigation wraps at
  narrow window widths instead of extending past the window edge.

- A failed GPU query no longer prevents the chat agent from receiving CPU,
  memory, and readable GPU state. Failed selected devices appear as unavailable
  with their original index and error reason, rather than disappearing or
  contributing invented zeros to aggregates. Serialized agent state adds
  `unreadable_gpus`; older state without that field still deserializes, and
  the local pre-merge name `gpu_errors` is accepted when reading state.

### Removed

- **The `vault` feature and `ironmon ai models`.** **Breaking** for builds that
  enabled `vault`: the feature no longer exists, and `--features vault` fails.
  IronMonitor sits on the stack's substrates layer and IronVault on the model
  plane above it, so the dependency pointed up through the layers and
  IronStack's registry checks failed on it. Removed by the stack owner's
  decision of 2026-09-25; listing the models a vault holds belongs to
  IronVault's own surfaces. The `ironvault` and `directories` dependencies go
  with it, and `enabled_features()` no longer reports `vault`.

### Changed

- **The minimum supported Rust version is now 1.94, up from 1.89.** This is a
  breaking change for anyone building on 1.89 through 1.93, and it is declared
  unconditionally even though only one optional feature needs it.

  `iceberg` 0.10.1 requires 1.94, and the `fleet-store` feature below depends on
  it. `Cargo.toml` has always held that one `rust-version` must cover every
  feature combination, on the grounds that a field meaning *"1.88, except…"*
  misleads anyone who does not already know the exception — the same defect as
  an ontology entity claiming a provenance stronger than its row can carry. A
  five-minor jump is an uncomfortable place to keep that rule and it was kept
  anyway.

  Both alternatives were weighed and are recorded in the manifest: `iceberg`
  0.8.0 builds on 1.88 but pins the store to a January 2026 API, and writing
  bare Parquet needs only 1.85 but produces files without the manifests and
  snapshots that make an Iceberg table an Iceberg table.

  A default build still compiles on 1.88. If you are pinned below 1.94, build
  without `fleet-store` and the floor does not bind in practice — but the
  manifest will refuse, so pin IronMonitor to 6.0.0 instead.

- **The privacy screens say what they mean.** `ironmon privacy` previously said
  "no code in this crate collects, aggregates or transmits telemetry", which was
  broader than the guarantee underneath it and was already untrue of the program
  as shipped: `ironmon record` writes a local metrics file and `ironmon serve`
  publishes metrics for a scraper.

  The guarantee has not changed and has not weakened: **there is no telemetry
  endpoint, and nothing is reported to the authors of this program.** The wording
  now draws the line where it actually falls — who chose the destination. Storage
  you set up yourself is not telemetry; it is your data going where you told it
  to.

- **"Available memory" means the same thing on every surface.** It was
  computed five different ways: the agent and the CLI backend used `free`, the
  TUI used `free`, the GUI's Memory tab used `free + buffers + cached`, and the
  GUI's JSON export used `free`. All five now use `total - used`, which the
  readers define as each platform's own available figure (Linux `MemAvailable`,
  Windows `ullAvailPhys`).

  The GUI Memory tab's formula was the one that contradicted itself. It is the
  Linux `free -h` approximation, but on Windows `ram.free` already *is*
  `ullAvailPhys`, standby list included, and `cached` is `SystemCache`, which
  Microsoft documents as the standby list plus the system working set. The
  standby list was counted twice, so the tab's "used" and "available" added up
  to more than the installed RAM whenever the cache was non-zero.

- **The GUI's JSON and CSV exports report memory in the unit they name.** Both
  published `RamInfo`'s figures — which are in KB — under `_bytes` / `bytes`
  without converting, so the snapshot copied by the JSON and CSV buttons gave
  total and used memory 1024 times too small.

### Added

- **A ratchet on partial corrections.** `tests/partial_correction.rs` fails
  when a struct that already has an `Option` numeric field gains a bare one --
  the shape where one reading was taught it could be missing and its siblings
  were not. The 76 structs that match today are a baseline that may only
  shrink, recorded as untriaged rather than approved.

- **A test that no reader helper's absence is thrown away.**
  `tests/discarded_absence.rs` finds every `fn` in `src/` returning
  `Option<numeric>` and fails on any call written `helper(..).unwrap_or(<literal>)`
  or `.unwrap_or_default()` that is not on its allowlist. That is the shape of
  most readings the fabricated-reading sweep fixed: `read_sysfs_u32(..)
  .unwrap_or(0)` reporting a watchdog pre-timeout as deliberately disabled, a
  cooling device as not throttling, a GPU clock as 0 MHz. Nine sites where the
  default was judged correct are listed, each with its reason and an exact
  count, and a second test fails on any entry that no longer matches its code.
  Putting instance eighteen's `.unwrap_or(0)` back makes it fail, naming the
  file and helper. It sees only the direct form: a discard after a closure
  boundary is not adjacent to the call and is missed, which the test says.

- **An agreement test for what the TUI and GUI paint.** The TUI and GUI collect
  nothing of their own, but each converts units for display, and nothing
  compared a rendered number to anything: `tests/plausibility.rs` checks the
  pipeline for self-consistency, which a uniform unit error passes.
  `tests/renderer_agreement.rs` renders each Memory tab headlessly with
  `--frame` — the text a person sees — and checks that the displayed total
  matches the ontology's `memory.total` and that the renderer's own used plus
  available equals its total. Restoring the GUI's old `free + buffers + cached`
  formula makes it fail with "used + available (72630 + 42967) does not equal
  its total (95890)".

- **An agreement test for the chat agent's context.** This crate reads the same
  hardware through four paths. The ontology is the reference, and the
  Prometheus exporters and the MCP tool surface each had a test comparing their
  fixed quantities against it. The built-in agent's context — what is rendered
  into the model's prompt — had none, and it was the path carrying the 93 MB and
  24-core errors. `the_agent_context_and_the_ontology_agree_on_what_does_not_move`
  compares installed memory, threads and physical cores. Putting the double
  division back makes it fail with "the agent says 93 MiB (97517568 bytes), the
  ontology 100547727360 bytes".

- **The model is no longer told a 94 GiB machine has 93 MB of RAM.**
  `agent::state::MemoryState` converted with `stats.ram.total / 1024 / 1024`.
  `RamInfo` is in KB — its fields say so, and the Windows reader stores
  `ullTotalPhys / 1024` — so one division gives MiB and the second gives GiB,
  which was stored in a field named `total_mb` and rendered to the model as
  "MB". On the machine it was found on, 100,547,727,360 bytes reached the model
  as "93 MB". A new test reproduces exactly that figure when the double division
  is put back.

  The same block told the model "Available: {} MB" from `ram.free`. `RamInfo`
  carries no "available" figure, and on Linux free excludes reclaimable cache,
  so it understated what was available. It is now `total - used`, which
  recovers each platform's own available figure: the Linux reader computes
  `used` as `MemTotal - MemAvailable`, and Windows as `ullTotalPhys -
  ullAvailPhys`. `backend::MemoryState::available_bytes` had the same mislabel
  and is fixed the same way.

  Nine other places in the crate divide a KB figure by 1024 twice; all of them
  name the result `_gb`, where that is correct.

- **The model is no longer told a 12-core CPU has 24 cores, or that a Mac's
  CPU is idle.** `agent::state::CpuState`, which builds the context
  `agent::engine` hands to the model, set `cores` to `stats.cores.len()` — one
  entry per *logical* processor — on every platform, beside `threads` taking the
  same value, despite a doc comment reading "Number of physical cores". On a
  Ryzen 9 9900X the model read "12-Core Processor (24 cores)". On macOS it was
  worse: the name was the literal `"Apple Silicon / Intel"`, a guess spanning
  two architectures, and utilisation was `0.0` beside the comment "Would need
  IOKit for real value". `cores` and `utilization` are now `Option`, the macOS
  name is read, and the context names physical and logical counts separately,
  or only threads when no physical count was reported. This is the sixth
  surface of a defect already fixed on five; see HANDOFF, "A 12-core CPU that
  read 24". On the machine it was found on, `cpu.cores.physical` is 12 and
  `cpu.cores.logical` is 24, both measured.

  `backend::CpuState` had the same defect and is fixed the same way. It was
  fixed first, in the belief that it was the model's context. It is not:
  `FullSystemState` has no production caller and is reachable only as library
  API.

- **One cache for the CPU's identity.** `cpu_microarch::cpu_identity()`
  probes the model name and physical core count once per process and is the
  single source for the TUI, the CLI backend and the agent.
  `cpu_identity_if_known()` never blocks, for the TUI's UI thread. Before this
  the TUI kept its own cache, the backend fix added a second, the agent read
  neither, and four modules each read `machdep.cpu.brand_string` themselves.

- **`MonitoringBackend::cpu_utilization()` and `memory_utilization()` return
  `Option<f32>`.** They returned `0.0` before any sample had been taken — an
  idle machine, reported for one never sampled. The identically named methods
  on `pipeline::Snapshot` already returned `Option`, so the same method name
  answered "not sampled" two different ways depending on which type you held.
  Nothing in the crate called these two, so the change reaches library users
  only.

- **An unreadable RAPL counter range is no longer published as a measured
  `u64::MAX`.** `rapl::EnergyReading::max_energy_range_uj` is `Option<u64>`.

  It fell back to `u64::MAX`, and the ontology published it with `measured`
  provenance, so an unreadable range reached agents as
  `power.rapl.N.max_energy_range = 18446744073709551615`. The fallback also fed
  the counter-wrap arithmetic: when a counter genuinely wrapped, the interval's
  delta became `(u64::MAX - prev) + curr` — about 18.4 terawatts for one core
  for one second, which a new test reproduces exactly when the fallback is put
  back. A wrap with no known range now skips that domain for the interval,
  since no delta is recoverable, and the range is published through `push_opt`
  so an unread one is `unavailable` with a reason.

- **Memory bandwidth figures are no longer computed from a lookup table
  presented as this machine's memory speed.** `BandwidthEstimate::speed_mts` and
  its five derived bandwidth fields are `Option`.

  When the SMBIOS speed was missing, the Linux and Windows readers substituted
  `MemoryGeneration::typical_speed_mts()` — 5600 MT/s for DDR5, 3200 for DDR4 —
  and the ontology published it as `memory.bandwidth.speed` with
  `specification` provenance, with peak, achievable and STREAM-triad bandwidth
  published as `derived` from it. That is the defect class `AGENTS.md` names by
  example: a plausible constant arriving through the same field as a reading.

  **The fallback also defeated its own guard.** When SMBIOS could not be read
  at all, `infer_from_cpu()` returned `DDR4`, 3200 MT/s and a dual-channel
  layout as constants. The resolver already withholds the whole bandwidth chain
  when the generation is `Unknown`, with a careful explanation of why — but this
  fallback said `DDR4`, so the guard never fired, and a machine whose memory was
  not read at all published DDR4-3200 dual-channel as a specification of
  itself. It inferred nothing from the CPU despite its name. It is now an
  error, which the resolver already reports correctly as "the memory
  configuration needed for an estimate is not readable here".

  The resolver's guard is extended from "generation unknown" to "speed not
  read", which was the adjacent branch of the same fallback.

- **A DIMM whose configured speed was not reported no longer claims to run at
  its rated speed.** `memory_topology::DimmInfo`'s `speed_mts`,
  `configured_speed_mts` and `ranks` are `Option<u32>`, and
  `MemoryTopology::estimated_bandwidth_gbs` is `Option<f64>`.

  **All three readers substituted the rated speed for a missing configured
  speed:** Linux with `if conf_speed_str.is_empty() { speed_mts }`, Windows with
  `ConfiguredClockSpeed.unwrap_or(speed)`, and macOS by assigning
  `configured_speed_mts: speed_mts` unconditionally, since `system_profiler`
  reports no configured speed at all. Rated and configured are precisely the
  two figures that differ when XMP or EXPO is not enabled, so this asserted
  "your memory runs at its rated speed" on exactly the machines where that is
  least certain.

  It reached agents. The resolver published `memory.dimm.{n}.configured_speed`
  behind a `> 0` guard, and the substituted value was non-zero, so it passed.
  The guard was correct for the fabricated *zeros* elsewhere in this struct and
  could not see a fabrication that was not zero.

  **It also silenced the advice the Profiles tab exists to give.** That tab
  says *"DIMM is running at X MT/s but is rated for Y — enable XMP/EXPO"* when
  configured is below rated. With configured copied from rated, the two were
  always equal, so the warning never fired — on every Mac, and on every Windows
  machine where WMI returned no `ConfiguredClockSpeed`. Those are the machines
  most likely to have XMP off. The tab now says when the comparison cannot be
  made rather than staying silent in a way that reads as "running at rated
  speed".

  `ranks` was `1` on Windows (beside the comment *"WMI doesn't expose rank count
  easily"*) and on macOS, and Linux fell back to `1` when SMBIOS carried no
  `Rank` field. Single-rank is a specific, consequential claim — rank count
  affects achievable bandwidth, which is what this module estimates.

  `estimated_bandwidth_gbs` came from `speeds.max().unwrap_or(0)` fed into
  `estimate_bandwidth(0, ..)`, publishing 0.00 GB/s for a machine whose DIMMs
  could not be read.

  `parse_mts` now treats a parsed `0` as absent: SMBIOS Type 17 defines zero as
  "unknown" in its speed fields, which the same reader already applied to
  `voltage`.

  **Not changed: `capacity_bytes`**, documented as *"0 means empty slot"*. The
  macOS reader derives `populated` from it, so a slot whose size string does not
  parse is reported as empty — a real defect. Fixing it redefines how slot
  population is determined in three readers, which is a design decision rather
  than a mechanical one, and it is recorded in `HANDOFF.md` as open.

- **A cooling device whose state could not be read no longer reports that the
  CPU is not being throttled.** `thermal_zone::CoolingDeviceInfo`'s `cur_state`
  and `max_state` are `Option<u32>`, and `utilization_pct()` returns
  `Option<f64>`.

  For a cooling device `cur_state: 0` is a real and reassuring state: **not
  throttling**. On a `Processor` device it means the CPU is running at full
  speed. `read_sysfs_u32(..).unwrap_or(0)` therefore reported "no thermal
  throttling" for every device whose state could not be read — the comfortable
  answer to the question someone chasing an unexplained slowdown is asking.
  `utilization_pct()` returned `0.0` for an unread state, for an unread range,
  and for a device reporting no range, all of which are the figure for a device
  doing no cooling at all.

- **`voltage_regulator::VoltageRegulatorInfo::num_users` is `Option<u32>`.** The four
  sysfs reads above it in the reader each keep the `Option` their helper
  returns; this was the fifth, on the next line, and alone discarded it with
  `.unwrap_or(0)`. Zero consumers is a real state for a regulator, so an unread
  count read as an idle one.

- **`core::gpu::GpuFrequency` stops undoing the first fix this sweep made.**
  `current`, `min` and `max` are `Option<u32>`.

  `gpu::GpuClocks::graphics` was the very first field in this sweep to be made
  `Option`, so that a GPU clock that could not be read would not show as 0 MHz.
  The Windows reader then built this struct with
  `di.clocks.graphics.or(di.clocks.sm).unwrap_or(0)`, flattening that straight
  back to zero for every Windows GPU. NVML's clock calls went through
  `.ok().unwrap_or(0)` — a `Result` converted to an `Option` and discarded in a
  single expression — and the Linux iGPU devfreq reader discarded three in three
  lines. Two readers set `min: 0` beside a comment saying no minimum is
  reported.

  The CLI guarded with `current > 0 || max > 0`, which kept "0 MHz (0-0 MHz)"
  off screen for an unread clock and also hid a GPU genuinely clocked to 0 MHz
  in deep idle.

- **A watchdog whose boot status could not be read no longer reports that it
  did not reset the machine.** `WatchdogStatus::active` and `boot_triggered`
  are `Option<bool>`.

  ```rust
  let state_str = Self::read_sysfs(&path.join("state")).unwrap_or_default();
  let active = state_str == "active";              // unread -> "not active"
  let bootstatus = Self::read_sysfs_u32(&path.join("bootstatus")).unwrap_or(0);
  let boot_triggered = bootstatus != 0;            // unread -> "not reset by watchdog"
  ```

  `boot_triggered` is the one that matters: it defaults to the comfortable
  answer to precisely the question someone investigating an unexplained reboot
  is asking. `watchdog_overview` now emits a recommendation saying the boot
  status could not be read, rather than staying silent in a way that reads as
  "no watchdog reboot". `active_count` counts only devices known to be ticking,
  which is what its name claims.

  `triggered` stays a plain `bool` and is documented as always `false`: no
  sysfs attribute reports it and no reader ever sets it. That is a fact about
  this crate rather than about the device, so `Option` would misrepresent it.

- **Watchdog attributes that were not read no longer read as configuration.**
  `WatchdogInfo`'s `pretimeout_secs`, `min_timeout_secs`, `max_timeout_secs` and
  `firmware_version` were bare `u32` filled with `.unwrap_or(0)`, four lines
  below a `timeout_secs` that had already been made `Option` with a doc comment
  explaining that *"`unwrap_or(0)` published a watchdog with a zero-second
  timeout, which would fire immediately and is not a configuration any device
  holds"*. The helper they all call, `read_sysfs_u32`, already returns `Option`.

  `pretimeout_secs` is the one that matters most, and it is the opposite of the
  `timeout_secs` case: it is documented *"(0 = disabled)"*, so zero is a real
  configuration rather than an impossible one. `unwrap_or(0)` therefore did not
  merely invent a number — it invented a specific, plausible and checkable
  claim, that an administrator had turned the pre-timeout off, about a device
  whose `pretimeout` attribute was never read.

- **`ironmon cli power` stops contradicting itself.** With no rails it printed
  *"No hwmon power rails on this platform (Linux exposes these; Windows does
  not)"* — wrong in three ways, and most visibly on the platform it named as
  the working one:

  - It printed that sentence **on Linux**, where it reads as a contradiction.
  - Linux rails come from `ina3221x` on i2c, which is Jetson-class hardware,
    not from hwmon generally. An ordinary Linux desktop has none, so the
    absence is normal rather than a gap.
  - Windows does produce rails — battery rails, via WMI — so "Windows does
    not" is false there too.

  Each platform now says what is actually true where it is read.

- **A fan nobody measured no longer reports that it is fine.**
  `fan_control::FanInfo::speed_percent` was bare `f32` beside five `Option`
  siblings, and `FanInfo::new` set it to `0.0`. The Windows WMI path pushes
  fans with no speed source at all — `Win32_Fan` exposes no tachometer, as a
  comment right there says — so every fan on that path reported a speed of
  exactly zero.

  Three predicates read that value, and all three answered confidently about
  fans that were never measured:

  ```rust
  pub fn is_potentially_stalled(&self) -> bool {
      self.speed_percent > 10.0 && self.rpm == Some(0)
  }
  ```

  **That returned `false`** — a thermal-safety check reporting *no problem*
  about a fan with no readings. `is_running()` likewise returned `false`, a
  positive claim that the fan is stopped, from two absent readings. All three
  now return `Option<bool>`, and `fan_summary` filters on `== Some(true)` so a
  check that could not be performed lands in neither list rather than being
  silently counted either way.

  `FanCurvePoint::speed_percent` in the same file is *not* affected: it is a
  configured setpoint, not a reading, and a curve point has one by
  construction.

  `observability::api` had `speed_percent: Some(fan.speed_percent as u8)` — a
  correctly-typed `Option` field filled unconditionally, the same shape as the
  GPU utilisation defect.

- **The Linux `/proc/meminfo` reader stops inventing memory figures.** Every
  accumulator started at `0` and every value came through `.unwrap_or(0)`, so a
  missing or unparseable line became a measurement. Fixed two ways, because the
  two halves are different problems:

  - `MemTotal`, `MemFree` and `MemAvailable` land in bare `u64` fields that
    cannot express absence. A `/proc/meminfo` without `MemTotal:` is a broken
    system rather than a machine with no memory, so the reader now **fails**
    instead of reporting zero — matching macOS and Windows, where the syscall
    failing fails the whole call. Those two platforms derive the same three
    figures from syscalls, so their bare fields are genuine readings and the
    struct did not need widening.
  - `Buffers`, `Cached`/`SReclaimable` and `Shmem` land in `Option` fields that
    exist for exactly this reason, and were filled `Some(accumulator)`
    regardless. A kernel with no `Buffers:` line reported `Some(0)` — a measured
    zero through a field typed to say "not reported", which
    `RamInfo::buffers`'s own documentation describes as the defect it was
    introduced to fix.

### Fixed

- **The TUI no longer draws an unread GPU figure as zero.** An adapter with no
  source for its clocks, temperature or power -- the AMD iGPU on Windows --
  showed "0 MHz", "0°C" and "0/0W"; these are dashes now. The memory
  percentage, which printed as an empty "(%)" on every card, prints.

- **Windows disk capacity is the drive's length.** It came from
  `Win32_DiskDrive.Size`, a geometric figure that drops the last partial
  cylinder -- 2.6 MB short on every drive measured. It now reads
  `MSFT_PhysicalDisk.Size`, matching `Get-PhysicalDisk` to the byte.
  The disk kind comes from the same class's `BusType` and `MediaType`
  instead of the model name, which classified any SCSI-attached drive,
  hard disks included, as an NVMe SSD.

- **A Linux snapshot no longer waits on missing daemons: 150 s to 23 s.**
  `fwupdmgr` is bounded at 8 s and no longer runs twice (Secure Boot reads its
  efivar alone); the Bluetooth device walk is skipped when no adapter exists,
  instead of waiting out `bluetoothctl`'s 30 s timeout.

- **Bluetooth stops claiming what it did not read.** **Breaking:**
  `BluetoothAdapter::powered` is `Option<bool>` -- an unreadable Linux file was
  "on", and Windows reported PnP health as radio state. Windows no longer
  reports paired peripherals as connected, and `set_adapter_power`, which
  changed only a struct field, now returns `NotImplemented`.

- **Linux NUMA node memory is the node's memory, not its id.** The parser took
  the first number on `Node 0 MemTotal: 48111256 kB`, so node 0 reported 0
  bytes and node 1 reported 1 kB. `memory.numa.{n}.memory` now reads the
  figure.

- **A process whose I/O counters were refused no longer shows zero I/O.**
  On Linux, unprivileged, most other users' processes; on macOS, all of them.
  **Breaking:** `ProcessMonitorInfo::io_read_bytes`, `io_write_bytes` and
  `handle_count` are `Option`. The TUI shows `?` for unknown.

- **An unread core count is no longer "zero cores".** `cpu.microarch.physical_cores`
  and `logical_cores` were published as specifications of 0 when the platform
  did not report them (common on ARM Linux), and `cpu.microarch.smt_enabled`
  as a measurement that SMT was off. They are now unavailable with a reason,
  and the three entities are nullable.

- **RAPL power totals can say nothing was measured.** **Breaking:**
  `PowerSnapshot`'s three totals are `Option<f64>`, `None` when no domain of
  that class produced a delta rather than `0.0`; `RaplMonitor::efficiency()`
  returns `Option<PowerEfficiency>`, `None` until package power is measured,
  instead of analysing a zero it assumed.

- **A DIMM whose size could not be read is no longer reported as an empty
  slot.** Presence now comes from evidence -- a module row, a status field, a
  size that parsed, a part number -- and is unknown when there is none.
  **Breaking:** `DimmInfo::capacity_bytes` is `Option<u64>`, `populated` is
  `Option<bool>` and `capacity_gib()` returns `Option<f64>`;
  `memory.dimm.{n}.populated` is nullable.

- **PowerShell helpers no longer run the user's profile.** Ten spawns lacked
  `-NoProfile`, costing about 0.8 s each where a profile exists and letting
  anything it printed corrupt the output being parsed. The boot-duration entity
  also stopped running the whole boot monitor for one field (new:
  `BootMonitor::read_boot_time`). A debug snapshot went from about 45 s to
  28.5 s on the machine measured.

- **The TPM reader takes 30 ms instead of 6 s unelevated.** It no longer asks
  the Administrators-only `Win32_Tpm` class when the process is not elevated
  (the refusal took 6.6 s to arrive), and reads the service key and device node
  in-process rather than through PowerShell. Readings are unchanged.

- **The firmware inventory reads in-process: 2.2 s to 76 ms.** Readings are
  unchanged. A Windows BIOS's `estimated_age_days` is now computed -- its date
  never parsed before -- and the age is exact rather than counting 30-day months
  and 365-day years, which was off by two weeks a year.

- **`process.{pid}.cpu` is the share over an interval, as it says.** Each
  snapshot sampled processes once, which yields each process's lifetime
  average; an idle process that had been busy earlier read 2.3% where it was
  using nothing. The resolver now samples twice, 250 ms apart, and the MCP
  server primes its process monitor at startup. New:
  `ProcessMonitor::sample_cpu_times`.

- **Processes Windows will not let IronMonitor open now report their memory.**
  Unelevated, a third of the processes on a typical machine -- `dwm.exe`,
  `lsass.exe`, most `svchost` instances -- were listed with zero memory, CPU,
  handles and I/O, which also left them out of every "largest by memory" list
  an agent or the ontology reported. Those figures now come from the kernel's
  process table, which needs no process handle.

- **Linux process memory and CPU time use the system's page size and tick
  rate.** They were a literal 4096 bytes and 100 Hz; on an ARM64 kernel with
  16 KiB or 64 KiB pages, every process's memory read 4x or 16x too small.

- **`ping` output that was not understood is no longer "unreachable".** The
  parser matches English output only; on a localised Windows it recognised
  nothing and reported a reachable host as unreachable with 100% loss. It now
  returns an error when no statistics line was recognised. **Breaking:**
  `check_connectivity` returns `HashMap<String, Option<bool>>` and
  `NmapScanResult::is_up` is `Option<bool>`, `None` where ping gave no verdict.

- **macOS no longer publishes a memory configuration it did not read.** The
  bandwidth estimator looked the memory generation, speed and channel count up
  from the CPU brand string (every M3 variant alike), and the ontology published
  them as specifications. macOS exposes none of the three, so
  `MemoryBandwidthMonitor::new()` now returns an error with that reason and
  `memory.bandwidth.<none>` carries it.
  `memory.bandwidth.channels` and `max_channels` are now nullable.

- **A resolver that declines is no longer reported as missing.** When a
  resolver stopped at a `<prefix>.<none>` diagnostic, its entities were filled
  with "no resolver bound on this build". They now carry the diagnostic's
  reason. Affected `memory.bandwidth.*`, `cpu.microarch.*` and
  `system.service.count.*`.

- **Free memory on Windows is free memory.** `RamInfo::free` was the
  *available* figure on Windows -- the standby cache included -- and reached
  agents through six MCP tools and Prometheus as `memory_free_bytes`: 60.9 GB
  "free" on a machine with 31.7 GB free. It now reads
  `\Memory\Free & Zero Page List Bytes` through PDH's English counter names.
  **Breaking:** `RamInfo::free`, `ai_api::MemorySummary::free_mb` and
  `observability::MemoryMetrics::free_mb` are `Option`; an unread figure is
  null in tool output, absent from Prometheus, and an em dash in the GUI.

- **macOS `vm_stat` parsing no longer reads a missing line as zero pages.** A
  missing line now fails the parse instead of understating free, used or
  cached memory.

- **One failing GPU no longer reads as no GPU.** The ontology answered any
  adapter's query failure with `gpu.<none>` -- "this domain enumerated nothing"
  -- and dropped every adapter's readings, and the chat agent's context failed
  outright. Both now report each adapter that read, and name each one that did
  not: a new declared diagnostic, `gpu.{n}.<unreadable>`, carries the error,
  and `agent::SystemState::unreadable_gpus` tells the model. Indices do not
  shift.

- **`gpu.{n}.utilization` is never a measured null.** An adapter with no
  utilisation counter was published as `measured` with a null value; it is now
  `unavailable` with a reason.

- **The Apple Neural Engine no longer reports a utilisation.** It was the ANE's
  measured power divided by a ceiling from a per-chip table -- 8 W for any chip
  the table did not name -- and reached the TUI's accelerator panel. The same
  defect was fixed for the Apple GPU earlier. `powermetrics` reports no ANE
  activity, so `NpuInfo::utilization` is `None`. `cpu_info`'s per-cluster
  `power_watts`, a fixed 40/60 split of one CPU figure, is `None` too. The
  table and an unread GPU core count are removed, and with them a
  `system_profiler` process spawned on every Apple GPU read.

- **`firmware::FirmwareInventory::risk_score()` returns `Option<u8>`**, `None`
  when no firmware entry was read, instead of `0` -- the lowest-risk score.
  **Breaking** for direct library callers.

- **`interconnect::InterconnectLink::latency_ns` is renamed
  `estimated_latency_ns`.** Every value is a constant per link type; the name
  now says so. **Breaking** for direct library callers.

- **`scheduler` declines off Linux instead of reporting an idle machine.**
  `SchedulerMonitor::new()` returned an empty analysis on platforms with no
  `/proc`; it now returns `IronError::UnsupportedPlatform`. On Linux,
  `avg_runqueue_depth`, `max_runqueue_depth` and `busiest_cpu` are `Option`,
  `None` when `/proc/schedstat` gave no rows rather than 0 -- `busiest_cpu: 0`
  named CPU 0 from no data. **Breaking** for direct library callers of those
  fields.

- **`wsl` no longer lists the Windows driver store as GPUs.** `WslInfo::gpu_devices`
  enumerated `/usr/lib/wsl/drivers` -- 941 driver packages, FireWire and ACPI
  among them -- and is removed; WSL2 exposes no adapter list through the
  filesystem. `cuda_available` was true on every WSL2 install because it counted
  that directory; it now requires `libcuda.so`. **Breaking** for direct library
  callers of `gpu_devices`.

- **A flaky TUI test.** `sync_snapshot_populates_display_state_from_collector`
  asserted `!app.sync_snapshot()` against a live, ticking collector, so a
  genuinely new generation arriving between two calls read as a broken
  generation guard. It now asserts the property it means — a second sync
  returns true only if the generation moved.

- **`FilesystemInfo`, `ProcessDiskIo` and `DiskMetrics` report what was read.**
  `FilesystemInfo`'s total/used/available were bare `u64`; Linux fills them from
  a successful `statvfs` and is fine, but the Windows path flattened nullable
  WMI fields with `.unwrap_or(0)`, so a drive with a null `Size` became a
  filesystem of zero bytes with zero in use. `usage_percent()` returned `0.0`
  for an unread filesystem — an empty disk, the most reassuring possible answer
  to a question nobody could answer.

  `ProcessDiskIo`'s four counters were accumulators starting at `0`, beside a
  `cancelled_write_bytes` that was already `Option` because it is only set when
  its line appears. A process whose `/proc/<pid>/io` lacked `rchar:` reported
  having read no bytes.

  Carried through to `observability::DiskMetrics`, `backend::DiskState`, the
  Prometheus exporter (one series per figure actually read), the GUI filesystem
  rows, `health.rs` and the disk example.

  Also `numa::refresh_macos`, which had `let mut total_mem = 0u64` — the same
  defect the previous entry fixed on Linux and Windows, in the one path neither
  of those compiles.

- **NUMA nodes no longer report memory nobody read, and the imbalance ratio no
  longer asserts balance.** `NumaNode`'s five memory and hugepage fields and
  `NumaSummary`'s total and two imbalance ratios are `Option`.

  The single-node fallback carried this, above two zeroes:

  ```rust
  // Neither is read. `memory_used_bytes` was `total_mem`, which says
  // every byte on the machine is in use.
  memory_free_bytes: 0,
  memory_used_bytes: 0,
  ```

  An earlier fix had changed `memory_used_bytes` from one unobserved value to
  the opposite unobserved value and written down that neither was read.

  **`memory_imbalance_ratio` is the `max_distance` defect again, in the same
  struct.** That field's doc — three lines above — explains that a bare `u32`
  falling back to `10` asserts uniform memory access, and that *"the fallback
  was inside the valid range, so no consumer's bounds check could tell it from a
  reading"*. The imbalance ratios fell back to `1.0`, which means perfectly
  balanced, and is likewise inside the valid range. Both now return `None`.

  Also: `parse_node_meminfo` returned `(0, 0, 0)` for an unreadable node;
  `extract_kb` returned `0` for an unparseable line; per-node hugepage counts
  were `0` on a kernel built without hugepage support and on Windows, where the
  concept does not apply; and `GetNumaAvailableMemoryNodeEx` failing yielded `0`
  available bytes. `ontology/resolve.rs` guarded with
  `(node.memory_total_bytes > 0).then(..)` and now asks the type directly — so a
  node genuinely reporting 0 bytes is published as the reading it is.

- **`io_scheduler::IoStats` is `Option` throughout, and a device with no stat
  file no longer reports twelve zeroes.** The field that flagged this was
  `BlockDeviceIo::size_bytes` — the *third* struct in this crate holding a
  disk's size from the same sysfs `size` attribute, and the third to flatten it
  with `.unwrap_or(0)`. What the flag led to was larger.

  `read_stats` read the file with `unwrap_or_default()`, so a device with **no
  `stat` file at all** produced an empty string, no fields, and twelve counters
  of zero — a device reporting it had served no I/O since boot. All twelve are
  now taken positionally with `.copied()`, so a missing file leaves them all
  absent and a short line leaves only its tail absent. That second case is real:
  the `stat` line gained discard counters in Linux 4.18.

  **The ambiguity was already documented at the point that suffered from it.**
  `read_iops_from_stats` carried this, verbatim:

  > `None` rather than the `0.0` this returned before, because `read_time_ms ==
  > 0` has two meanings and neither is "this device does zero reads per second":
  > either it has genuinely never served a read, or the counters were never
  > populated — which is every platform but Linux, where `IoStats` is
  > constructed with zeros.

  The author diagnosed it exactly and guarded with `== 0`, which also discarded
  the genuine zero they were trying to preserve — the same sentinel trap as the
  disk `> 0` guards. The three derived helpers now ask both questions
  separately: `None` if the counters were not read, and `None` again if the
  device spent no time reading, the latter now a division guard rather than a
  proxy for the former.

- **A GPU whose performance counters never answered no longer reports a
  measured 0% utilisation.** `windows_helpers::EngineUtilization::overall` was
  bare `u8` beside five `Option` per-engine fields, and fell back to `0` when no
  counter was found:

  ```rust
  data.engines.overall = if total_count > 0 { .. } else { 0 };
  ```

  **This is the first instance in the sweep to have leaked back in behind a
  field that was already correct.** `GpuDynamicInfo::utilization` is
  `Option<u8>` — that was the very first thing fixed in this sweep, precisely so
  a failed read could not read as an idle card. The Windows WMI paths in
  `amd.rs` and `intel.rs` then wrote `utilization: Some(perf.utilization)`,
  wrapping the fabricated zero back up as a measurement. A correct type does not
  help if a caller can fill it unconditionally.

  `dedicated_used` and `shared_used` are `Option` too. Capacity and usage now
  fail independently, so an adapter whose size WMI reported but whose usage
  counters did not answer says exactly that, rather than one standing in for the
  other. On Intel iGPUs, `shared + dedicated` needs both counters and is `None`
  if either is missing.

- **Two more disk capacities the disk pass walked past.**
  `smart::SmartDiskInfo::capacity_bytes` and `disk::traits::NvmeInfo::
  total_capacity` were both bare `u64` holding the same quantity that
  `DiskInfo::capacity` had just been fixed for, and both are `Option` now.

  Each sits directly beneath a comment explaining why it should have been
  `Option`, written by an earlier partial correction that stopped one field
  short. `NvmeInfo`'s reads *"They are `Option` because a `controller_id` of 0
  is a real controller and `num_namespaces` of 0 is a real answer — neither can
  stand in for 'not read'"*, and the very next field was `total_capacity: u64`.

  `SmartDiskInfo` had four construction sites setting a literal `0` and a
  Windows one using `item["Size"].as_u64().unwrap_or(0)`. One of those four is
  in the fixture for `a_drive_with_no_readable_counters_is_not_graded_healthy`,
  where every other field is `None` — the capacity was the single value in that
  test contradicting its own name.

  `NvmeInfo::total_capacity` is the clearest instance of a pattern that showed
  up repeatedly in this sweep: `nvme_log::IdentifyController` has parsed it as
  `Option<u128>` all along, using `(total != 0).then_some(total)` to tell an
  absent field from a zero one. **The absence was established correctly at the
  parse layer, carried three call frames, and was discarded on the last line of
  its journey** by `.unwrap_or(0)`. Same shape as the macOS `size_bytes`
  flattening fixed alongside the disk pass.

- **Power rails report what they read, and an unread rail no longer poisons a
  moving average.** `core::power::PowerRail` held `voltage`, `current`, `power`
  and `average` as bare `u32` beside `warn` and `crit`, which were already
  `Option` — the same structural tell as the six before it. All four are
  `Option` now, as are `TotalPower`'s two fields and `total_watts()`.

  Three separate fabrications sat behind it:

  - The Linux INA3221 reader filled `voltage` and `current` with
    `read_file_u32(..).unwrap_or(0)`, then computed `power = voltage * current`
    from them. One unreadable file produced a rail drawing exactly 0 W —
    indistinguishable from a rail that is switched off, and summed into the
    system total as if measured.
  - The Windows battery path wrote `current: 0, // Not exposed by this class.`
    The comment was correct and the field said 0 mA.
  - `PowerStats::empty()` set the total to `0`. Its own doc comment already
    complained about this — *"**This reads nothing.** It returns zero draw on
    every rail"* — and recorded that three defects had come from misreading it
    as a constructor that gathers data. The type can now say what the comment
    had to.

  **`PowerAverageTracker` is the reason this one was worth more than a single
  wrong sample.** `update_stats` fed `rail.power` into an exponential moving
  average every cycle. A `0` for an unread rail does not produce one wrong
  reading; it enters a weighted history, drags every subsequent average down,
  and takes several cycles to decay out — so one missed read distorted a
  window. Rails with no reading are now skipped rather than fed a zero, and a
  new test asserts that nothing enters the EMA's history for a cycle that read
  nothing.

  `TotalPower::power` sums as `Option`, so one online rail with no reading
  makes the total unknown rather than silently smaller — the understating error
  being the worse one for anything sizing a power budget.

- **`current_freq_khz` is `Option`, and macOS no longer reports every core
  pinned at its ceiling.** This was the item the previous sweep named and left,
  because the field was bare `u64` and used too widely to change at the time.
  The real count was 31 references, 24 of them inside `cpufreq.rs` itself.

  The macOS reader had `cpu.current_freq_khz = freq / 1000; // Approximation`,
  where `freq` came from `hw.cpufrequency_max`. So every core on every Mac
  reported `is_max_freq() == Some(true)` and `freq_percent() == Some(100.0)` —
  from a number that describes the hardware's ceiling and nothing happening now.
  **An approximation that cannot be told apart from a measurement is not an
  approximation.** It is not substituted with anything; macOS exposes no
  per-core current frequency through sysctl, and the field now says so.

  `CpuFreqInfo::new` set the same field to `0`, which made `is_min_freq()`
  return `true` for every unread core — `0 <= min` holds for every minimum
  there is — and `freq_percent()` return `0.0`, an idle processor. All four
  helpers (`freq_percent`, `is_max_freq`, `is_min_freq`, `is_turbo`) now return
  `None` without a current reading, guarded by a new test that checks each of
  them in both directions.

  `CpuFreqSummary`'s three aggregates are `Option<u32>`. The average was summing
  `0` for unread cores and dividing by the full core count, so it fell with each
  unreadable core while still looking like a mean; `min_freq_mhz` used
  `.unwrap_or(0)`, so one unread core made the reported fleet minimum zero.

  **A second copy of the same defect turned up one module over** and is fixed
  with it: `power_profile::CpuFreqConfig` held `current_freq_mhz`,
  `min_freq_mhz` and `max_freq_mhz` as bare `u32` filled by `.unwrap_or(0)`,
  beside a `base_freq_mhz` that was already `Option`. Its consumer guarded with
  `if freq.max_freq_mhz > 0 && freq.min_freq_mhz > 0`, a test doing two jobs —
  skip an unread pair, avoid a division by zero — that could not tell them
  apart. It now only does the second.

- **Disk capacity and I/O counters are `Option`, and the `> 0` guards that hid
  the fabrication are gone.** This is the sixth and last instance from the
  fabricated-reading sweep, and the one with the widest blast radius, because
  the invented value travelled three layers before anyone looked at it.

  `DiskInfo.capacity` and the four `DiskIoStats` counters were bare `u64`. On
  Linux, `/proc/diskstats` fields were parsed with `.unwrap_or(0)`, so a field
  this kernel did not provide became a device that had served no I/O since
  boot. `DiskInfo::capacity` came from `read_sysfs_u64("size")?`, which at least
  failed loudly — but dropped the whole device from the enumeration, turning an
  unreadable attribute into a disk that does not exist.

  `pipeline::DiskSnapshot` then carried `total: u64, used: u64` and wrote `0`
  into both whenever `filesystem_info` returned nothing. Every consumer guarded
  with `total > 0` before dividing, and that guard is the interesting part: it
  is why the fabrication never crashed anything, and also why nobody found it.
  The sentinel and the genuine absence are the same value, so a disk that really
  reports zero bytes and a disk we failed to measure rendered identically — as
  `0.0 GB / 0.0 GB (0%)`. One TUI panel did not guard at all and printed `NaN%`.

  All of them are `Option` now, through `disk::traits`, `pipeline::DiskSnapshot`
  and the TUI's `DiskInfo`:

  - `DiskIoStats::total_bytes` and `total_ops` return `Option`, `None` if either
    side is unread — a total over one known and one unknown counter is not a
    total.
  - The served endpoint omits `ironmon_disk_usage_percent` entirely for a disk
    whose capacity was not read. A scraped `0%` is a fact about a disk; an
    absent series is Prometheus's own way of saying nothing was reported.
  - The TUI prints `-- GB` and `--%`. The disk gauge still draws empty, because
    a bar has no width that means "unknown" — but the label beside it says so.
  - Fleet totals in the TUI sum as `Option<u64>`, so one unreadable disk makes
    the total unknown rather than quietly short by an unknown amount.
  - The `disk_readings_are_self_consistent` plausibility test dropped its
    `|| total == 0` escape hatch, which had been excusing exactly the unread
    case it existed to catch.

  The general finding, now recorded in `HANDOFF.md`: **when a type cannot
  express absence, the absence becomes a plausible value.** The reader invents
  one, the consumer defends itself with a sentinel filter, and the filter then
  discards the genuine readings that happen to equal the sentinel.

- **`CpuFreqInfo::is_max_freq` no longer answers "yes" for every core, and
  frequency fields are now `Option`.** `min_freq_khz` and `max_freq_khz` were
  bare `u64` beside a `base_freq_khz` that was already `Option`. With an unread
  maximum stored as `0`, `is_max_freq` compared `current >= 0` and returned true
  unconditionally; `freq_percent` returned `0.0`, reading as an idle core.

  Both, plus `freq_percent`, `is_max_freq` and `is_min_freq`, are `Option` now.
  Two Windows substitutions went with them: the current frequency was used as
  the maximum when WMI reported none (making any core look pinned at 100%), and
  a registry *base* frequency was assigned to `max_freq_khz` — it goes to
  `base_freq_khz`, which exists for it.

- **Motherboard sensor readings that could not be taken are absent rather than
  zero, and this changes public API.** `TemperatureSensor.temperature`,
  `VoltageRail.voltage` and `SensorReading.value` were bare `f32` while the
  thresholds beside them (`max`, `critical`, `min`) were already `Option`.

  One backend had already been forced into a fabrication by that: on Apple
  Silicon, if `ioreg` output merely contained the word "temp", it reported a
  "SOC Die" sensor at **0.0 °C** with a plausible 100 °C maximum and 110 °C
  critical, under a comment conceding that real values need an IOKit API it does
  not call. A die at 0 °C with credible thresholds is worse than no sensor,
  because it looks like working instrumentation.

  The HTTP field `temperature_c` in `TemperatureSensorContext` is `Option<f32>`
  too, serialising as `null` beside the thresholds that always were. The
  alternative — dropping unreadable sensors from the response — would hide a
  board that exposes a sensor nobody can sample, which is a different fact from
  a board without one.

- **ECC memory error counts that could not be read are no longer reported as
  zero, and this changes a public API.** `EdacCsRow`, `EdacMemoryController` and
  `EdacOverview` typed their counters as bare integers, so an unreadable sysfs
  counter became `0`.

  It did not stop there. The ontology resolver published that zero as
  `provenance: measured` — the one provenance that satisfies `is_observation()`
  — so an agent asking `memory.ecc.correctable_errors` was told, as a confirmed
  observation, that the machine had recorded no memory errors. "Zero errors" and
  "the counter could not be read" are opposite conclusions, and the first one
  says the RAM is healthy.

  Counters are `Option` now. A total is `None` if *any* controller's counter was
  unreadable, rather than summing the readable ones into a number that looks
  complete and is silently low — an undercount is the dangerous direction here.
  The resolver emits `unavailable` with a reason, which is what its own
  early-return paths already did.

- **GPU readings that could not be taken are now absent rather than zero, and
  this changes a public API.** `gpu::traits::Clocks`, `Utilization` and `Memory`
  had core fields typed as bare numbers — `graphics: u32`, `gpu: f32`,
  `total: u64` — while the vendor-specific fields beside them were `Option`.
  Absence was inexpressible, so every backend wrote `0` for a read that failed.

  A GPU reporting 0 MHz, 0% or 0 bytes of VRAM is not a plausible reading; it is
  the absence of one. Those fields are `Option` now, and
  `Memory::utilization_percent` returns `Option<f32>` rather than `0.0` for a
  percentage of a total nobody read.

  **If you read these fields, you will get a compile error.** That is the point:
  the old signature promised a number it could not always supply, and the error
  is how you find out which of your readings were fabricated.

  Affected readers, all on the preferred Linux path for their vendor:
  `amd_rocm` clocks, utilization and VRAM; `intel_levelzero` clocks, utilization
  and memory — including two fallbacks that returned `Ok` with every field zero;
  and `nvidia_new` clocks, which called `.ok()` and then discarded the `None` it
  had just produced.

  The bundled examples printed or filtered those zeros. `amd_monitor` printed
  `0.0%` and `0 MB / 0 MB` as measurements; `all_gpus` and `intel_monitor`
  guarded with `> 0`, which worked as a sentinel and also hid a GPU genuinely
  idling at 0%. All four now print the reading or say why there is not one.

### Added

- **`fleet-store`** — an optional feature storing per-host, per-tick metrics in
  an Apache Iceberg table, for fleets too large for the single-machine file that
  `ironmon record` writes. Off by default and not part of `full`: it is a
  ~50-crate dependency graph, and it is what raises the Rust floor above.

  Rows keep the distinction the rest of IronMonitor keeps. Every measured column
  is nullable, so a card that reported nothing stays separable from a card that
  reported zero — `AVG(gpu_utilization)` over the table already does the right
  thing, because SQL aggregates skip nulls. A machine with no accelerators still
  writes a row rather than vanishing from the fleet.

  **The join key is not a hardware identifier.** Grouping by a board UUID, a disk
  serial or a MAC would put exactly the values this project withholds into the
  one artefact that leaves the machine. The key is generated locally from the
  operating system's random source, discloses nothing about the host, and can be
  rotated — which a serial cannot, and which is precisely what makes a serial an
  identifier.

### Fixed

- **The Overview tab no longer paints past the right edge of the window.** A row
  reserved 190 px for a Send button and a 172 px status label, so the text field
  absorbed the difference and the row overran at every window size. Widening the
  window moved the overrun instead of removing it.

- **The window fits the Overview, after the Overview has loaded.** It opened at a
  fixed 1400x900 and the tab did not fit. It is now measured at runtime and only
  once the collector has published a real snapshot — measured before that, a
  three-GPU machine looks like a machine with no accelerator cards, because the
  warm-up generation describes none by construction.

- **Three tabs right-aligned their contents outside the window.** `Accelerators`,
  `Memory` and `Disk` used a right-to-left layout, which aligns against the
  scroll area's content box rather than the window — so they overran by the same
  number of pixels at every width. The Disk tab additionally laid out 990 px of
  fixed-width columns in a window whose advertised minimum is 800.

## [6.0.0] - 2026-08-19

### Added

- **`ironmon status`** — a one-screen summary of the machine, terse by default and
  `--ascii` for the OS logo in the neofetch style, colourised when stdout is a
  terminal. It reads through the same resolver as `snapshot`, so the two cannot
  disagree about one machine.

  Anything unreadable prints the reason rather than a dash. "No GPU detected"
  and "GPU enumeration failed" call for different responses, and this is the
  surface people paste into issues.

- **`ironmon snapshot --format json-ld`** — a linked-data hardware report. The
  existing JSON says what the readings are and not what any of the words mean;
  the `@context` resolves ironmon's terms to IRIs and its units to QUDT, so an
  agent that has never seen IronMonitor can interpret the graph.

  Units map to QUDT where a mapping exists and not where it does not:
  `identifier` and `text` are not quantities. A wrong `@type` is a
  machine-readable claim that a GUID is a measurable amount of something.
  Absence survives the encoding — an unavailable reading is a node with no
  value and a `ironmon:unavailableReason`, never a zero or a null.

- **`ironmon ids`** — the intrusion detectors, which had no command until the
  capability catalogue was joined to the command list and reported that they
  were reachable from the library and from nothing typeable.

- **Package energy and platform sensors in the ontology.**
  `power.rapl.{n}.*` and `board.sensor.{n}.*`, each with a `<none>` diagnostic
  carrying why when the cluster is empty. Both readers previously returned an
  empty list where a reason existed only in a source comment.

- **Four system entities that were read and never named**:
  `system.hostname`, `system.os.version`, `system.kernel.version` and
  `system.architecture`. `os_info` had them all along; nothing exposed them.

- **A capability and vocabulary ontology.** `ontology::capability` declares each
  surface and platform's level of support — including `unverified`, for code
  that compiles and has never run on hardware. `ontology::vocabulary` declares
  the closed value sets an agent parses, so `{"status":"no_baseline"}` can be
  handled exhaustively. Both are cross-checked against the code by tests derived
  from the declarations rather than written beside them.

### Fixed

- **Three live defects found by renaming the zero-constructors.** The rename was
  queued as cosmetic. It was not: `CpuStats::new()` and friends returned
  fabricated numbers behind a name that reads like a reader, and going to change
  it turned up three places that had been believing them.

  - **`IronMonitor::snapshot_cpu` and `snapshot_memory` returned zeros.**
    Public API, documented as "snapshot current statistics", implemented as the
    zero-constructor. Every library consumer calling them received 100% idle,
    no cores, and no memory. They now read the platform: 24 cores and 76.7% idle
    on the development machine where they previously reported nothing.
  - **Health checks could never fire.** `SystemHealth::check` computed CPU usage
    as `100 - idle` from the zero-constructor, so it always saw 0% and no
    threshold could be crossed. It now reads: 23.4% CPU, 51.4% memory, and it
    correctly reports elevated swap as a warning.
  - **The Prometheus exporter published 0% CPU on every scrape.** Same
    arithmetic, same cause, in the integration whose entire purpose is to be
    believed by a time-series database.

  This is the third, fourth and fifth defect from this one pattern; two GUI
  cases and one HTTP-server case were found earlier. The name was doing the
  damage, so the name is gone.

### Changed

- **BREAKING: `CpuStats::new()`, `MemoryStats::new()`, `PowerStats::new()` and
  `ProcessStats::new()` are now `empty()` and return `Self` rather than
  `Result<Self>`.** Building a zeroed struct cannot fail, and the `Result` was
  inviting `?` at call sites that then read like they had gathered something.

  `empty()` says what it does. Callers wanting a reading want the per-platform
  readers, or `IronMonitor::snapshot_cpu` and `snapshot_memory`, which now
  actually read.

  `tests/zero_constructors.rs` still runs, and its list of known fabricators is
  now empty: no `new()` in this crate returns a fabricated reading. Adding one
  fails the build.

## [5.2.0] - 2026-08-17

### Added

- **The tuning loop is closed: `ironmon tune` can now measure whether a setting
  helped, and undo it if it did not.** `tuning::verify` measures a metric before
  a write, waits a settle period, measures again, and reverts on a demonstrated
  regression. `serve::cycle_verified` runs a tuning pass that way, and each
  `AppliedOutcome` carries the `Verdict`.

  5.1.0 made writes reversible but left nothing to decide *whether* to reverse
  them. A tuner that can apply and undo without telling the two apart is still
  guessing, it just guesses in both directions.

  **The registry of metrics is deliberately empty, and that is the feature.**
  Declaring a metric is a claim that a particular number moves when a particular
  setting changes, and the obvious candidate did not survive being checked: the
  natural metric for a CPU power-scheme change is achieved clock speed, and on
  Windows `CallNtPowerInformation(ProcessorInformation)` reports a nominal one.
  Measured here — 16 spinning threads took system idle from 79.7% to 11.4% and
  every core reported exactly 4400 MHz throughout, before and after. A verifier
  built on it would have said "no change" for every power scheme in existence
  and been believed. So `active_scheme_guid` has no metric, and the honest
  output is `unverifiable`.

  Consequently `Verdict::Unverifiable` is the default outcome rather than the
  exception, and is kept distinct from `Unchanged`: "we looked and could not
  tell" is not "we looked and found nothing". `AppliedOutcome.verdict` being
  `None` is a third fact again — nobody looked, because the cycle was not a
  verifying one.

  Only a measured regression triggers a revert. Not `Unchanged`, and not
  `Unverifiable` — undoing on "I could not tell" would reverse nearly every
  write this crate makes, which is a way of ignoring the measurement rather than
  a safer use of it. Noise is handled by comparing medians of sampled windows
  against a threshold that is the larger of the metric's declared minimum effect
  and the scatter the two windows actually showed, so a jittery metric raises
  its own bar instead of producing confident verdicts from noise.

  `revert_cycle` skips writes that verification already undid; reverting a
  revert would restore the value the loop had just measured as worse.


- **macOS CPU and memory now resolve in the ontology.** `read_cpu_stats` and
  `read_memory_stats` in the resolver had no macOS arm: they returned `None`
  unconditionally, and the resolver then reported "the platform CPU reader
  returned an error" — which was false, since no reader had been called.

  Eight entities were affected. `cpu.total.utilization`, `memory.total`,
  `memory.used` and `memory.utilization` carried that fabricated cause;
  `cpu.model`, `cpu.cores.logical`, `cpu.cores.physical` and `cpu.total.idle`
  came back as "no resolver bound on this build", all four of them declared
  non-nullable, so the schema was promising values it never delivered.

  Everything needed was already in `platform::macos` and unused — `per_core_ticks`
  (the only source of nice time), `aggregate_ticks`, `vm_stat`, `sysctl_u64`,
  `swap_usage`. This adds the two adapters that assemble them and wires both
  resolvers. Where macOS genuinely has nothing it says so: `governor` is left
  empty, which the resolver reports as unavailable with a reason, and per-core
  frequency is `None` rather than a nominal figure — the mistake Windows makes
  with `CurrentMhz`, documented in `tuning::verify`.

  Verified on `macos-latest` in CI, which is the first time these readers have
  executed at all.

- **`ironmon ai models` reports what is in an IronVault model vault**, behind a
  new `vault` feature that is **off by default**. It lists each stored model's
  name, format, version count, stored and compressed size, checksum and
  metadata, as a table or as JSON.

  The integration is deliberately read-only. IronMonitor does not store, fetch,
  decrypt or delete anything; it reads the vault's metadata index, which
  IronVault exposes without a passphrase, and reports it. A locked vault is
  still fully reportable — verified against a real vault holding two models
  across three versions, with `"unlocked": false` in the JSON output.

  **Reading a vault leaves no trace.** `security.audit_log` is disabled for the
  read, and the vault directory is byte-identical before and after: verified by
  comparing the full file listing across two consecutive reads.

  `VaultStatus` keeps the outcomes that this crate's ontology requires to stay
  distinct once serialised — `not_installed` (no IronVault on this machine),
  `absent` (IronVault is present, this path holds no vault), `present`, and
  `failed` with a reason. Collapsing the first two would report an empty path
  as though a vault had been looked for and not found.

### Fixed

- **CI had been failing on every run for over a week, across two published
  releases, and is green again.** Twelve consecutive red runs spanning 5.0.0 and
  5.1.0. That is why the `cli` break below shipped: the job written to catch it
  was reporting the fault the whole time, and a pipeline that is always red
  reports nothing anyone reads.

  Seven defects, each hidden behind the one before it because a failing job
  cancels the rest:

  - Three clippy errors in `cfg(target_os = "linux")` code, which a Windows
    machine never compiles.
  - `revert_without_confirmation_is_refused` asserted `NeedsConfirm` for
    `active_scheme_guid`, a Windows-only setting. macOS registers no writable
    settings, so the refusal correctly comes back as `NotWritable` from the
    handler lookup. The test now asserts the invariant that holds everywhere —
    an unconfirmed revert never writes — then the platform-appropriate refusal,
    asking the handler registry which case applies rather than restating its
    `cfg`s.
  - `every_documented_command_exists` read a sentence in `HANDOFF.md` beginning
    "IronMonitor already detects…" as a command. Self-inflicted, by pushing a
    docs-only change without re-running the suite.
  - `resolve_gpu` reported all three of its failure paths as an unavailable
    `gpu.0.name`, asserting an adapter exists that could not be read when the
    truth is none is known to exist. They now use `gpu.<none>`, the declared
    per-domain diagnostic that already existed for exactly this.
  - `board.firmware.{n}.version` resolved to the literal `"n/a"` with `measured`
    provenance on virtualised firmware.
  - `diagnostics_do_not_contradict_the_readings_beside_them` counted every row
    in a domain, including unavailable ones that assert nothing, so
    `gpu.<none>` beside three unread GPU settings looked like a contradiction.
    It now counts observations, as its own documentation always described.
  - `pci.*.link.speed` resolved to `"unknown"` with `measured` provenance.

  Four of those seven are the same fault — an absence dressed as a reading —
  which is the one thing this crate's ontology exists to prevent. It is now
  caught by a final pass over the assembled snapshot, modelled on the range gate
  beside it. Guarding the individual push helpers was tried first and failed
  twice, because it requires knowing the complete set of helpers and that guess
  was wrong each time.

  **The lesson worth keeping is about the signal, not the bugs.** A red pipeline
  nobody reads and a green one that checks nothing fail in exactly the same way:
  they return the same value regardless of input. This project has now hit that
  three times — 839 passing tests over a GUI that reported no GPUs on a
  three-GPU machine, a test failing three runs in five and read as noise, and
  this.

- **`--no-default-features --features cli` builds again.**
  `handle_gui_frame_command` names `ironmonlib::gui` and was not behind
  `#[cfg(feature = "gui")]`, though its only caller was. The omission broke
  nothing at runtime and broke the `cli` feature completely.

  This is the same failure the CI feature-isolation job was written for after
  3.0.0 — a feature that only builds because some other feature supplies what it
  is missing — recurring after the 5.0.0 GUI restore, which means it has been
  live since then. All 19 advertised features plus the no-feature build are now
  verified to compile in isolation.

- **The Peripherals tab no longer waits 24 seconds for data it does not show.**
  System info was collected by one background thread that ran seven WMI queries
  and sent nothing until all seven finished. Two of them dominate: measured here,
  `get_driver_versions` takes 20.3s and `get_system_temperatures` 2.9s, against
  0.7s for `get_peripherals` itself. The Peripherals tab paints USB and PCIe and
  no driver table at all, so it sat on a spinner for the duration.

  Headless reads gave up at 30s and returned a bare title. Intermittently:
  `ironmon gui --frame --tab peripherals` produced nothing usable in **three runs
  out of five**, and `every_gui_tab_paints_text` failed at the same rate. It now
  passes ten consecutive runs, and the tab returns in 8.8s with 192 lines of
  content instead of two.

  The collector sends two instalments, split by cost rather than by tab, and the
  two duplicated copies of the thread body — which had already drifted by one
  `sleep` — are now one function. The System Info tab still waits for the slow
  queries, because it genuinely displays them.

  This was live in every release since the tab existed, and the test that should
  have caught it did catch it — just not reliably enough for anyone to believe
  it. An intermittent failure that nobody chases is a passing test.

- **The declared minimum Rust version was wrong, and is now 1.88.** The manifest
  said 1.70. Building against every installed toolchain shows the crate has not
  compiled on 1.70 since the egui GUI was restored in 5.0.0: `eframe` and
  `egui_extras` pull in `image 0.25.10` and `home 0.5.12`, which declare 1.88
  themselves, and `image` reaches an edition-2024 crate (`pxfm`) that pre-1.85
  cargo cannot even parse. 5.0.0 and 5.1.0 both shipped with a `rust-version`
  that nothing built against and no CI job checked.

- **`virtualization::detect::cpuid` compiles on 1.88 again.** The `unsafe` block
  around `__cpuid` had been removed as a no-op — true on current Rust, where the
  intrinsic is safe to call, but on 1.90 and earlier it is still `unsafe` and the
  crate did not build at all. It is restored under `#[allow(unused_unsafe)]`,
  which satisfies both. The same edit also splits the function per architecture:
  it previously named `core::arch::x86_64` in its return type while being gated
  on `any(x86, x86_64)`, so a 32-bit x86 build could never have compiled.

### Notes

- The `vault` feature raises the required Rust version to **1.89** for builds
  that enable it, because that is IronVault 7's MSRV — verified by building with
  and without the feature on 1.88 and 1.89. ironmon's own floor stays at **1.88**,
  which is why the dependency is optional rather than default: the 4.0.0 release
  raised the floor for a GUI dependency and that was a mistake worth not
  repeating.

- **Upstream finding, IronVault 7.** `VaultConfig::new()` has side effects — it
  creates the config, data and cache directories and writes a `config.yaml`
  before anything has been read. There is no non-creating path resolver, so a
  read-only caller cannot ask "where would the vault be?" without bringing one
  into existence. ironmon works around this with an `installed()` probe that
  checks for the directories itself and refuses to construct a config when they
  are missing. If IronVault gains a resolver that does not write, that probe
  should be deleted.

## [5.1.0] - 2026-08-12

### Added

- **Applied settings are reversible.** `ApplyHandler::read_current` reads a
  setting before it is written, `ApplyOutcome.previous` records what was
  overwritten, `profile::apply::revert_setting` puts it back, and
  `tuning::serve::revert_cycle` undoes everything one tuning cycle applied, in
  reverse order.

  Until now `ironmon tune --apply` could change a machine and had no way to change
  it back: the handler trait could only write, and an outcome recorded only what
  was requested. An autonomous tuner that can move a machine in one direction
  only is not something to leave running unattended.

  A revert goes through `apply_setting`, so it is confirmed and audit-logged on
  exactly the same terms as the write it undoes. Where no prior value was
  recorded — because the handler could not read the setting — revert refuses
  rather than writing a default: putting a machine into a state it was never in
  is a worse failure than leaving it where the caller put it.

  `read_current` is implemented for the Windows active power scheme
  (`PowerGetActiveScheme`, verified against `ironmon profile explain
  active_scheme_guid`, which reaches the same value through unrelated code) and
  for the Linux cpufreq governor. The Linux path is written by inspection and has
  not been run.

- **Unattended writes must be reversible.** `profile::apply::apply_setting_reversible`
  refuses when the value currently in effect cannot be read, and the automatic
  tuning server uses it. `apply_setting` still writes in that case, for attended
  callers who can be told "this cannot be undone" and decide for themselves.

- **A failed read is retried before a setting is declared unreadable.** Observed
  during testing: `PowerGetActiveScheme` failed once on a machine running several
  compiles, then read normally. Without a retry a transient failure silently
  converts a reversible write into a one-way one — the write succeeds, no prior
  value is recorded, and nothing says so until someone tries to undo it.

### Changed

- `ApplyOutcome` gains a `previous` field and derives `PartialEq`. The field is
  `#[serde(default)]`, so audit records written before 5.1.0 still deserialise.

## [5.0.0] - 2026-08-12

### Changed

- **The Dewey GUI is withdrawn and the egui GUI is restored.** 4.0.0 replaced a
  ~10,000-line egui application with a ~2,100-line Dewey one, and 4.0.1 through
  4.0.4 spent four releases trying to make the replacement presentable. It never
  got close. Running the two side by side is the clearest statement of why: the
  original shows nine metric cards including live GPU temperatures, six
  sparkline charts with axes and min/max, a threshold legend, an uptime and task
  status line, an AI ask bar, and JSON/CSV export — and it detects three NVIDIA
  GPUs on a machine where the Dewey port reported
  `Accelerators: unavailable — Failed to initialize COM`.

  The port was not only less finished to look at. It was reading less hardware,
  and the tests said nothing about either fact: they asserted that each tab
  emitted named nodes, which the port did faithfully while showing a fraction of
  what it replaced.

BREAKING CHANGE: `deweygui` is no longer a dependency, the `dewey-gui` feature
and the `ironmonlib::gui_dewey` module are removed, and `gui --script` speaks
ironmon's own `goto` / `assert` / `capture` vocabulary again rather than Dewey's
JSON agent protocol. `ironmonlib::gui::headless` and `gui::app::IronMonitorApp`
are back. MSRV returns to 1.70 — Dewey's edition 2024 was the only thing that
required 1.85.

### Known issues carried back

- The headless path keeps its 30-second deadline and per-tab settle predicate.
  Avoiding that machinery was the argument for the migration, and it is the price
  of this reversal.

## [4.0.4] - 2026-08-12

### Changed

- **The Overview is rebuilt from the egui GUI's own widgets**, read out of git
  rather than approximated. 4.0.3 had the original palette on a layout I had
  invented, which is why it still did not look like ironmon.

  - The Glances-style **QuickLook strip**: four labelled mini-bars across a 32px
    surface panel, threshold-coloured, with the reading beside each. This sat at
    the top of the original Overview and is the most recognisable thing about
    it.
  - **Section headers**: a 14px cyan title followed by a hairline rule to the
    right edge. The rule is what made a ironmon pane identifiable at a glance, and
    4.0.0 had dropped it entirely.
  - **Metric cards** at their original 140x70 proportions -- a 3px accent stripe
    down the left edge in the device colour, an 11px secondary title, an 18px
    value in that colour. The 4.0.3 tiles were three times the size with a 30px
    number and no stripe.
  - A dense two-column process table, split evenly, the way htop fills a
    terminal rather than leaving half the pane empty.

### Fixed

- QuickLook draws no bar for counts. TASKS and DISKS are not percentages, and a
  bar at 0% reads as "nothing" — the opposite of "32 tasks".

## [4.0.3] - 2026-08-11

### Changed

- **The GUI is a dashboard rather than a list of readings.** Overview is a row
  of stat tiles -- a small tinted label, the number at 30px, a supporting line
  and a load bar -- over two panels holding the process table and what is
  attached to the machine. The previous pane spelled every reading as
  `label: value` at one size and one weight, so nothing was findable without
  reading all of it.

- **Colour is reserved for things worth looking at.** Values stay neutral until
  they cross 60%, then go amber and red. Domain tints sit on section labels and
  load bars, not on every row. Colouring everything by status had turned a
  healthy machine into twenty green rows all saying "fine", which is the same as
  saying nothing.

- Near-black ground with lifted cards, hairline borders and a 12px radius, one
  accent for the active tab, 20px padding throughout, and 13px rows.

- **The original `CyberColors` palette is back**, recovered from git rather than
  reinvented: GitHub-dark grounds (13,17,23 / 22,27,34 / 30,37,46) under the
  device-class neons the TUI also uses -- cyan CPU, green accelerators, magenta
  memory, orange disk, blue network. Section titles carry their device colour
  again, and stat tiles show their number in it. 4.0.0 had replaced all of this
  with a neutral palette of my own, which is the main reason the port stopped
  looking like ironmon.

- Threshold bands are the original four at 90 / 70 / 50, not the three at 85 /
  60 the rewrite used, so a machine at 55% reads cyan again rather than green.

### Fixed

- Stat tiles clamp their supporting line. A provider failure --
  `Failed to initialize COM: HRESULT ...` -- is longer than the card and ran out
  past its border.

## [4.0.2] - 2026-08-11

### Fixed

- **The GUI window was barely usable, and the tests could not see it.** The
  window opened at Dewey's default 800x600 titled "Dewey App", because
  `Model::title` and `ProgramOptions` were both left at their defaults. At that
  width every reading fell off the right edge, so the first pane showed a column
  of grey labels with no values beside them. `gui --frame` could not catch this:
  it renders through `TestBackend` into a fixed 1280x800 area that no real
  window has.

- **Nothing in the GUI was clickable.** `handle_event` matched the Tab and 'r'
  keys and had no `Event::Mouse` arm at all. Clicks now select tabs, and number
  keys jump straight to one.

- **Clicks landed on the wrong tab.** Dewey's `Tabs` sizes each tab to its label
  rather than to an equal share of the bar, so equal-width arithmetic selected
  the neighbour. `view` now measures the same way the widget does and records
  the spans for `handle_event`.

- **The selected tab was invisible.** `Tabs` fills the active tab with
  `style.background`, which had been set to the bar's own background colour.

- **Progress bar labels were unreadable.** Dewey paints them in the style's
  foreground — the same colour as the fill — so the text vanished as the bar
  filled, exactly when it was worth reading. Readings now sit in their own row.

### Changed

- The GUI has a visual design: a colour per domain, green/amber/red thresholds,
  two-column rows, and panes on cards. Failures read as failures — red for
  unavailable, grey for loading — so neither can be mistaken for a measurement.
  This carries the intent of the deleted `CyberColors`, not its 1,167 lines of
  custom widgets; the gauges and sparkline treatments are not back.

- Overview fills the window: load bars, the three busiest cores, top processes,
  attached storage, and the busiest network interfaces.

## [4.0.1] - 2026-08-11

### Fixed

- **The GUI violated the Vulkan spec on every frame.** Running `ironmon gui` under
  a Vulkan validation layer produced
  `VUID-vkQueueSubmit-pSignalSemaphores-00067` continuously: a binary semaphore
  still bound to a pending presentation was being resubmitted, because wgpu's
  Vulkan surface path reuses one semaphore across swapchain images rather than
  one per image. It rendered, but undefined behaviour that happens to work on
  this driver is not the same as working.

  The fault is wgpu's, beneath both this crate and Dewey — the chain is Dewey →
  eframe → egui-wgpu → wgpu, and Dewey's egui path contains no semaphore or
  swapchain code of its own. `wgpu_hal::vulkan` appears in the log because that
  is where the validation callback is installed, not because it authored the
  mistake.

  The GUI now runs on Dewey's `agpu` backend, which manages its own surface
  semaphores and already carries a workaround for a related wgpu 24.x cleanup
  panic. Measured after the switch: no validation output at all during rendering,
  and a clean exit on `WM_CLOSE` — teardown being the specific moment that other
  wgpu bug strikes.

  Only `gui::run` changes. `gui::frame` and `gui::script` render through Dewey's
  `TestBackend` and touch no GPU, which is also why the full 839-test suite
  passed without a hint of this: the interactive surface is not the one the tests
  cover.

## [4.0.0] - 2026-08-11

The GUI is now built on [Dewey](https://crates.io/crates/deweygui), nervosys'
agentic-first GUI framework. The ~10,000-line immediate-mode egui implementation
is gone.

### Breaking

- **MSRV is 1.85**, up from 1.70. Dewey is edition 2024. Cargo resolves
  `rust-version` per crate rather than per feature, so this applies even to
  builds that do not enable `gui`.
- **`ironmonlib::gui::headless` is removed.** Its job — render a tab without a
  display — is now `gui::frame`, which returns the ontology tree as JSON rather
  than painted text.
- **`ironmonlib::gui::app::IronMonitorApp` is removed**, along with the rest of
  the egui implementation. `gui::run`, `gui::frame` and `gui::script` are the
  public surface.
- **`gui::run` returns `Box<dyn Error>`** instead of `eframe::Error`.
- **`gui --script` speaks Dewey's agent protocol** — one JSON request per line —
  instead of the bespoke command vocabulary IronMonitor had invented.

### Why

3.9.0 fixed a bug where four tabs rendered only a spinner under `gui --frame`.
Their contents loaded on background threads collected by
`check_background_loaders`, which runs only inside the interactive event loop, so
the headless path never collected them. The fix taught the headless path to pump
the loaders: a 30-second deadline, a per-tab settle predicate combining loader
flags with painted text, and two wrong attempts before it worked.

Dewey's answer is that the loaders were never the app's to pump. Background work
is a `Command::Task` the runtime owns and delivers as an ordinary message. There
is no "collect the loaders" step to forget, so there is no
headless-versus-interactive divergence to get wrong. The bug class is absent
rather than fixed.

The same applies to how the GUI is read. Every widget carries an `agent_id` and a
headless read returns named ontology nodes, so a test asks whether
`memory_total` is present instead of whether *some* text was painted — which a
spinner satisfies, and which is why four broken tabs passed the contract test for
six releases.

### Added

- All thirteen tabs render under Dewey: Overview, CPU, Accelerators, Processes,
  Memory, Network, Disk, System, Peripherals, Profiles, Connections, Network
  Tools, AI Assistant. `every_egui_tab_has_a_dewey_counterpart` asserts the count.
- `gui::frame(Some(tab))` renders any tab headlessly and returns its ontology
  tree. No deadline, no settle predicate: `init()` runs the loaders to completion
  because the runtime owns them.
- CPU history chart, replacing the `egui_plot` graph. It draws only from two
  samples on, since a one-point line chart is a dot implying a trend it cannot
  have.

### Fixed

- **The GUI showed 0 MB of memory and a fully idle CPU with no cores on Linux.**
  `MemoryStats::new()` and `CpuStats::new()` are zero-constructors, not readers.
  The egui GUI called the real per-platform readers only under
  `#[cfg(target_os = "windows")]` and fell back to the zero-constructors
  everywhere else. Both now call the Linux readers.

  `SystemStats::new()` in the same crate does the right thing and dispatches to
  the platform reader. The other two cannot follow it —
  `platform::linux::memory::read_memory_stats` calls `MemoryStats::new()?` as its
  starting struct, so making `new()` read would recurse forever. They are builder
  bases wearing a constructor's name; `empty()` would have prevented both defects.
  Renaming them is recorded as open work.

### Behaviour worth knowing

- **Network Tools runs nothing at load.** Ping, traceroute and port scans send
  packets to hosts the user names, so they now require an explicit action, and
  the pane says so on screen. `network_tools_runs_nothing_on_load` asserts the
  negative — the kind of guarantee that is otherwise lost silently, since a
  version that pinged on load would still render a pane and every other test
  would pass.
- **The AI pane does not probe backends at load.** Probing is a network call, and
  blocking a frame on one makes reading the GUI as slow as the slowest
  unreachable host.
- **Peripherals omits MAC and Bluetooth addresses, and System omits the serial
  number and machine UUID.** These panes are read by agents and pasted into
  issues. Connections *does* show remote addresses — they are the substance of
  that tab.
- Row caps are applied by loaders, not views, so the model states exactly what a
  tab can show and a headless read is not misled into thinking it received a
  complete table.

## [3.10.0] - 2026-08-10

A bare-metal Windows 11 desktop is no longer reported as a virtual machine.

### Fixed

- **`is_virtual_machine()` returned true on a Hyper-V root partition.** Windows 11
  enables virtualization-based security by default, which puts the host under a
  thin hypervisor: a physical desktop reports the "Microsoft Hv" CPUID signature
  exactly as a guest VM does. Every caller that read the vendor string and
  stopped there — `is_virtual_machine()`, `detect_platform()`, and the
  `system.virtualization.platform` ontology entity — has been wrong on ordinary
  Windows 11 hardware since virtualization detection was added.

  `hyperv_partition()` now reads the partition privilege mask from Hyper-V CPUID
  leaf 0x40000003. `CreatePartitions` (EBX bit 0) and `CpuManagement` (EBX bit 12)
  are root-only: the root partition is what creates and schedules guests, so a
  guest is never granted them. Both are required rather than either — one bit is
  a thinner reed than the pair, and they are set together on a root partition.

  Measured on this desktop: `ebx=0x002bb9ff`, with CreatePartitions,
  AccessPartitionId and CpuManagement all set. `ironmon get
  system.virtualization.platform` now answers `bare_metal [measured]`.

- **The ontology's 3.7.0 workaround is withdrawn.** That release reported
  `system.virtualization.platform` as *unavailable* rather than guess, on the
  grounds that this is the entity an agent consults before trusting every other
  reading and so the worst possible place for one. The entity now resolves as a
  measurement, which is what the workaround was waiting for.

- **All three "am I virtualized" paths route through one helper.**
  `hypervisor_indicates_vm()` is the single place the root-partition case is
  handled; `detect_platform()` had the identical defect on the Windows, macOS and
  Linux arms and was silently fixed by the same change.

### Verification

The root-partition side is measured here. The **guest** side is not verified
against a real Hyper-V VM — it follows from the TLFS privilege definitions, and
if it is wrong the failure mode is the status quo ante, a guest misreported as a
host. The new `partition_agrees_with_hypervisor_vendor` test deliberately does
not assert `Root`: it has to hold both on this desktop and in CI, where the
Windows runners are themselves Hyper-V guests on Azure — which is what exercises
the `Guest` arm no hardware here can reach.

## [3.9.0] - 2026-08-10

The headless GUI surface could not read four of its nine tabs.

### Fixed

- **`gui --frame` and `gui --script` rendered only a spinner for the disk,
  system, peripherals and profiles tabs.** Those four load their contents on a
  background thread, and the results are collected by `check_background_loaders`,
  which only runs inside the interactive event loop. The headless path draws a
  tab directly, so nothing ever collected them and the frame said
  "Loading disk information…" forever.

  It went unnoticed because a spinner *is* painted text, so
  `every_gui_tab_paints_text` passed. The four affected tabs are the ones
  carrying the SMART, PCI and USB work of the preceding six releases — an agent
  reading the GUI could see none of it.

  Headless reads now pump the loaders between frames until the tab settles or 30
  seconds pass, and report on stderr when the deadline was hit, so a slow read is
  distinguishable from a stuck one. All nine tabs render data: disk 6.7 s,
  peripherals 16.5 s (its loader runs several PowerShell CIM queries), the rest
  under 4 s.

- **`every_gui_tab_paints_text` now asserts a tab painted something besides
  placeholders**, which is the property that was actually wanted. Two earlier
  formulations were wrong: forbidding any placeholder failed a system tab that
  legitimately shows data while one section arrives, and requiring more than two
  substantive lines failed the AI tab, whose backend probe is deliberately not
  waited on — blocking every headless read on a network call would make reading
  the GUI as slow as a DNS timeout.

- **The settle predicate is per tab, not global.** A first version waited on
  every loader for every tab, which took the memory and network tabs from instant
  to twelve seconds waiting on a peripherals query they do not draw. It now
  consults only the current tab's loaders, combined with a check of the painted
  text — both are needed, because the disk tab has a third state between spinner
  and data ("No Disks Detected") that text alone cannot tell from a machine that
  genuinely has none.

- **`coverage_accounts_for_every_reading` was racy.** It compared `coverage()`
  against a second, independent `snapshot()` and asserted equal lengths — but
  instance counts move between calls on a live machine, so it was passing only
  while the box was quiet and failed once the suite got busier. `coverage_of`
  now tallies a snapshot the caller already holds.

## [3.8.0] - 2026-08-10

Use-case detection and hardware profile recommendations, with an automatic
server. AI and gaming are the first cases covered.

### Added

- **`ironmon tune`** — detects what the machine is being used for (AI training, AI
  inference, gaming, interactive, idle) and recommends the profile settings that
  suit it. `--watch N` turns it into the automatic server, re-evaluating every N
  seconds. `-f json` for the machine-facing form.

  **It recommends and writes nothing by default.** Applying needs `--apply` *and*
  `--confirm`, and every write goes through `profile::apply::apply_setting`,
  which refuses without confirmation and writes an audit record — the contract
  AGENTS.md states, which a server that quietly rewrote power settings would have
  made false.

- **Proposed values come from the hardware, never from a model.** This is the
  central constraint of the design. `Recommendation::basis` records where each
  value came from — an entry in the setting's own driver-declared choice list, or
  its reported default — and a setting that enumerates no choices is *skipped
  with a reason* rather than given a plausible-looking GUID or governor name.
  `tuning::tests::a_recommendation_never_proposes_a_value_the_driver_did_not_offer`
  makes that enforceable.

  The tempting design is to ask a language model for a power limit. That produces
  a number with no provenance that cannot be checked against anything the
  hardware said — the failure this repository's ontology exists to prevent, and
  worse here than in a reading, because a reading is only believed while a
  setting is *written*. A model may classify the workload, where being wrong
  costs a suboptimal profile. It may not choose values.

- **A local model classifies where one is running.** `tuning::classify` asks
  Ollama or LM Studio to pick among the `UseCase` variants, given the same signal
  summary the heuristics see, and parses the answer through `UseCase::parse`.
  Anything unrecognised is discarded and the deterministic path answers instead —
  the model cannot widen the answer space, only choose within it, so the worst
  outcome is a wrong label rather than an unknown one. Only local backends are
  considered: a description of what someone is doing at their desk is not
  something to post to a hosted provider silently. Every fallback records its
  reason in the evidence, so "no model was involved" is never silent.

- **Classification carries its evidence.** Every verdict reports the observations
  behind it and a coarse confidence: an identified AI framework outranks
  utilisation (a training run between batches is not idle), a known game
  executable is weaker evidence because the name table is necessarily incomplete,
  and unattributed GPU load is reported at 0.4 confidence rather than confidently
  mislabelled.

### Safety

- Unattended application is capped at `SettingRisk::Moderate` by a constant, not
  a parameter. `--max-risk dangerous` is **rejected with an explanation rather
  than clamped**, because a caller who asked for it has a different model of what
  the command does and clamping would let them keep it. `Dangerous` covers power,
  thermal, voltage and MSR writes; no unattended loop in ironmon writes one.
- `--apply` without `--confirm` exits 2 and writes nothing.

### Fixed

- **Signal collection resolved the entire ontology to read one number.** Getting
  CPU utilisation via `ontology::resolve::snapshot()` meant enumerating every
  disk's SMART, every PCI device and every USB descriptor on every tuning cycle.
  It now reads the platform CPU stats directly: the module's own test suite went
  from 31.9 s to 3.2 s, and a cycle is 2.55 s.

- **A timing assertion in the new tests was load-dependent.** It bounded absolute
  wall-clock at 5 s, passed when run alone, and failed inside the full suite,
  where hundreds of tests run in parallel and a cycle takes ~2.5 s. The property
  being asserted is that a stop request cuts the sleep short, so it now compares
  against a deliberately long interval instead of a small absolute time.

## [3.7.0] - 2026-08-10

The last of the ontology sweep that can be written without hardware this project
does not have, and one reading withdrawn for being wrong.

### Added

- **11 entities across three clusters**, 123 to 134.

  - **Virtualization** (4): platform, hypervisor, detection method, and whether
    the CPU exposes hardware virtualization. The detection method is recorded
    because virtualization detection is inference, and an agent weighing it should
    see what it rests on.
  - **NUMA** (4): node count, whether access is genuinely non-uniform, and per
    node the processor count and attached memory. A single-node machine reports
    `is_numa: false`, which is a reading; a machine the reader could not inspect
    reports nothing.
  - **ECC** (3): whether error correction is active and reporting, plus
    correctable and uncorrectable counts. Distinct from the per-slot `ecc` entity
    added in 3.4.0, which says the modules *carry* ECC bits: hardware capable of
    correction that is not reporting corrections is indistinguishable from
    hardware doing nothing.

### Fixed

- **`system.virtualization.platform` called a bare-metal desktop a virtual
  machine.** With virtualization-based security enabled — the Windows 11 default —
  the host OS runs as the Hyper-V *root partition*, so CPUID reports
  "Microsoft Hv" on real hardware exactly as it does inside a guest. The
  development machine, an ASUS desktop, was detected as a VM for this reason.

  Telling the two apart needs the partition privilege mask from Hyper-V CPUID leaf
  0x40000003, which IronMonitor does not read. Rather than guess, the entity resolves to
  `unavailable` with that explanation whenever Hyper-V is the detected hypervisor.
  This is the entity an agent consults before trusting every other reading, which
  makes it the worst possible place for a confident guess.

  The underlying `VirtMonitor::is_virtual_machine()` still returns `true` in this
  case for its other callers; that is recorded as open work rather than changed
  here, because its blast radius is wider than the ontology.

- **`system.virtualization.hardware_support` reported `false` on a CPU that
  supports AMD-V.** A running hypervisor masks the virtualization bits from CPUID,
  so `false` under one means "not visible", not "not supported" — the reading told
  an agent this CPU cannot virtualize while it was actively virtualizing. It is
  now `unavailable` with the reason whenever a hypervisor is present.

## [3.6.0] - 2026-08-10

PCIe link state on Windows, which completes the PCI domain.

### Added

- **Negotiated and maximum PCIe link speed and width on Windows**, so
  `pci.{addr}.link.*` resolves rather than being uniformly unavailable. This
  restores the comparison the entity pair exists for: on the development machine
  `0000:01:00.0` reports **x8 against a maximum of x16** — a card in a slot that
  trained at half width, which nothing in the system reports as an error.

  The values come from the PCI driver's device node properties
  (`DEVPKEY_PciDevice_CurrentLinkSpeed` and its three siblings) read through
  `CM_Get_DevNode_PropertyW`. The obvious route, `Get-PnpDeviceProperty`, reads
  exactly the same data and was measured at **25 s across 64 devices** — 0.4 s per
  device, a price a snapshot cannot pay. Two `cfgmgr32` calls per device instead:
  the whole PCI monitor, PowerShell enumeration included, now costs **0.62 s**.

  The property ids were read off a live device rather than recalled — the raw
  `{GUID} pid` is printed alongside the friendly name by `Get-PnpDeviceProperty`,
  and a wrong id returns a real number from the wrong property, which is plausible
  and wrong. The registry route was tried first and rejected: the device property
  store under `Enum\...\Properties` is ACL-blocked for a normal user, and
  unelevated operation is not negotiable here.

  23 of 64 devices report link state; the rest are host bridges and other non-PCIe
  devices, which report none because they have none.

### Fixed

- **A PCIe link speed encoding is a generation, not a rate.** The property holds
  `4` for a Gen 4 link; reporting that as the speed would describe a 16 GT/s link
  as slower than a Gen 1 one. Encodings 1–6 render as their transfer rates, and a
  generation newer than the table is passed through labelled rather than dropped
  or guessed at.

## [3.5.0] - 2026-08-10

Tests generated from the ontology instead of written per feature — and the three
defects they found on their first run.

### Added

- **`tests/ontology_conformance.rs`**, 21 tests that name nothing they check.
  They ask the ontology what exists, resolve it, and assert the rules the ontology
  documents about itself: that every declared entity is reachable, every reading
  traces back to the schema, every absence carries a usable reason, provenance and
  value never contradict, a `nullable: false` entity is never null, a value's JSON
  type matches its unit, nothing violates its declared range, and no enum's
  `Unknown` is dressed as a measurement.

  A domain added next year is covered by all of it on the commit that adds it,
  with no edit to the file. That is the point: the failure mode of a hand-written
  suite is that the newest reader is the least tested one, and this project has
  shipped five `Unknown`-as-measured entities across two releases, each caught by
  eye.

  Includes a coverage report (`-- --nocapture`) of declared, resolved and
  unavailable counts per domain, so the README's claims about reach can be checked
  rather than trusted, and a `the_harness_has_something_to_test` guard — a suite
  that derives its cases from data passes vacuously if the data collapses.

- **`Ontology::template_for`**, mapping a concrete id back to its entity —
  `gpu.0.name` to `gpu.{n}.name`. The inverse of expansion, and what an agent
  holding a reading needs to find its unit, nullability and range. It already
  existed privately in the resolver; the conformance tests need it, and so does
  anyone consuming a snapshot.

- **The PCI domain**, 10 entities, unblocked by the reader fix below.

### Fixed

- **The Windows PCI reader reported a device-instance path as the address and
  never reported the bound driver.** Both now come from
  `HKLM\SYSTEM\CurrentControlSet\Enum`, readable unelevated:
  `LocationInformation` carries the bus/device/function triple in its
  parenthesised tail, and `Service` carries the driver. Addresses are now
  conventional BDF — `0000:7a:00.0`, what `lspci` prints and what the Linux reader
  produces — so ids are stable across reboots. 49 of 64 devices on the development
  machine now report a driver where none did before.

  This is what 3.4.0 withheld the PCI ontology domain over. It ships now.

- **`cpu.cores.physical` was declared and never resolved.** Nothing filled it, so
  it fell through to the unbound sweep as `unavailable` on every machine, despite
  being declared non-nullable. Found by `non_nullable_entities_are_never_null` —
  precisely the class a hand-written suite cannot see, because there is nothing to
  write a test *about*. Now read from the microarchitecture reader.

- **`disk.{n}.nvme.power_state` and `.critical_warnings` were declared
  `identifier`** — a string unit — while resolving to numbers, so a consumer
  trusting the schema would have parsed them wrongly. Both are `count` now.

- **`disk.{n}.capacity` was declared non-nullable** but a USB mass-storage gadget
  with no medium reports no capacity at all. It is nullable, and says why.

## [3.4.0] - 2026-08-10

The ontology sweep continues: memory slot topology and USB inventory, and one
domain deliberately withheld.

### Added

- **19 more ontology entities**, 94 to 113, and an eleventh domain.

  - **Memory** gained 12 for per-slot DIMM topology — locator, populated,
    capacity, rated and configured speed, type, manufacturer, part number, ECC,
    data and total width, voltage. Speeds are counted in MT/s rather than given a
    frequency unit, because megatransfers are not megahertz and conflating them
    halves or doubles every figure. ECC is `derived`, not measured: no SMBIOS
    field states it, and it is inferred from the total width exceeding the data
    width — so it resolves to `unavailable` when either width is unknown, rather
    than to "no ECC" from two zeros being equal.
  - **USB**, a new domain, gained 6 — product, manufacturer, vendor and product
    ids, class and negotiated speed. Ids are keyed on bus and port rather than
    enumeration order, which shifts when an unrelated device is unplugged and
    would silently repoint every id.

  An empty DIMM slot resolves every field to `unavailable` with "this slot is
  empty" rather than to zeros, which would describe a module of no size running
  at no speed.

### Withheld

- **The PCI domain was written, tested, and not shipped.** On Windows the reader
  returns a device-instance path rather than a BDF address, and that path embeds
  a volatile instance id — so `pci.{addr}` would not have been stable across
  reboots, and ontology ids are a contract that may be added to but never
  repurposed. The same reader never populates the driver binding, so the resolver
  asserted "no driver is bound to this device" about every device on a machine
  where they plainly are.

  Fixing the Windows PCI reader is the prerequisite, not the ontology work; the
  declarations and resolver are straightforward once the address and driver
  fields are right. Recorded in HANDOFF.md.

### Fixed

- **The GUI's "USB Devices" heading contradicted the new `usb` domain**, which
  the ontology title-cased to `Usb`. Caught by
  `hardcoded_headings_do_not_contradict_the_ontology` on the commit that added the
  domain — the guardrail working exactly as intended, since a heading that spells
  a domain differently from its id space is what stops a user correlating what
  they see with what an agent can query. `USB` joins `CPU` and `GPU` in the
  acronym table.

- **`usb.{addr}.class` and `.speed` passed an `Unknown` enum variant through as a
  measured identifier** — the fourth and fifth occurrences of that shape in two
  releases, after `disk.{n}.health` and the two TPM fields in 3.3.0. Both now
  resolve to `unavailable` with the reason. The pattern is now called out in
  HANDOFF.md as the thing to check first when adding a resolver.

## [3.3.0] - 2026-08-10

SATA SMART attributes no longer need Administrator — by a different control code
than the one that was planned for it — and the agent-facing ontology grew by half
to name what the disk work had built.

### Added

- **34 new ontology entities**, taking `ironmon describe` from 60 to 94. An agent
  could read a drive's endurance through the library but could not discover it
  through `describe`, `get` or `snapshot`, which is the surface the agentic
  contract is written against.

  - **Disk** gained 15: `health`, `temperature`, `serial`, `kind`, the six
    `smart.*` counters, and six `nvme.*` fields including wear, data units and
    critical warnings. This is the 3.3.0 SMART work made discoverable.
  - **CPU** gained 8 for cache topology — per-level totals and per-instance size,
    line size and sharing map. Sizes are converted to bytes, because the platform
    sources state them in KiB and every other capacity in the ontology is bytes.
  - **Board** gained 11: firmware vendor, product, boot mode and a per-component
    inventory, plus TPM presence, version, manufacturer, status and measured-boot
    state.

  Three of these resolvers initially passed an enum's `Unknown` variant through as
  a measured string — `disk.{n}.health`, `board.tpm.version` and
  `board.tpm.status`. That is the same error as reporting an access denial as
  0 °C: it lets an agent record a health or attestation check that never
  succeeded. All three now resolve to `unavailable` with the reason. `DiskType`
  was also being rendered by `{:?}`, which lowercased `NvmeSsd` to `nvmessd`; the
  mapping is now spelled out.

- **`Unit::Hours`**, so lifetime power-on counts are not misstated in seconds.

- **ATA SMART attributes on Windows, unelevated**, via
  `IOCTL_STORAGE_PREDICT_FAILURE`. The full attribute table, the drive's own
  failure prediction, and — for the first time on Windows at any privilege level —
  reallocated and pending sector counts, which `Get-StorageReliabilityCounter`
  does not expose. Wired into `DiskDevice::smart_info()`, `DiskDevice::health()`
  and `smart::SmartMonitor`, so the collector most callers use no longer needs
  elevation for SATA drives either.

  The plan of record was `IOCTL_ATA_PASS_THROUGH`, and it cannot work: it is
  declared `CTL_CODE(..., FILE_READ_ACCESS | FILE_WRITE_ACCESS)`, so the I/O
  manager rejects it on the zero-access handle before the driver sees it, and a
  read/write handle on `\\.\PhysicalDriveN` requires Administrator. Issued on the
  handle that makes the NVMe path work it returns `ERROR_ACCESS_DENIED`, measured
  on all four drives of the development machine.
  `IOCTL_STORAGE_PREDICT_FAILURE` is `FILE_ANY_ACCESS` and returns the SMART READ
  DATA structure verbatim in its vendor-specific bytes, which is the same data by
  a route the access check permits.

  **The parse has not been run against a SATA drive** — the development machine
  has none, and on its NVMe drives and USB gadget the path returns `NotSupported`,
  which exercises the decline only. The 512-byte structure is parsed in
  `disk::ata_smart`, which is not target-gated, so its 14 tests over synthetic
  buffers run on all three CI platforms. Compare against `smartctl -A` once, on
  real ATA hardware, before trusting a number from it.

### Fixed

- **A drive reporting its own failure could be scored back to healthy.**
  `SmartMonitor::infer_health` recomputed a verdict from counters and overwrote
  whatever was already there. SMART trips on thresholds IronMonitor cannot read, so a
  drive that predicts its own failure can still present clean counters — and did
  present as `Good`. `Failed` is now left alone, being the one verdict that was
  read rather than inferred.

- **The SMART collector no longer re-runs per device.**
  `SmartMonitor::cached_disks()` shares one sweep, process-wide, for
  `CACHE_MAX_AGE` (2 s). `DiskDevice`'s implementations pick a single entry out of
  a list that enumerates every drive, so each of `health()`, `smart_info()` and
  `nvme_info()` used to pay for a full sweep — a subprocess on Windows, one
  `smartctl` per drive on Linux. A four-drive machine making all three calls per
  drive could take twelve sweeps where one would do.

  A sweep measures 1.23 s on the development machine (mean of five, release
  build); a warm `cached_disks()` call is free. The end-to-end saving depends on
  how many drives reach the fallback at all — on a machine whose drives are all
  NVMe or SATA, the passthroughs above already answer without a sweep, and the
  change is not visible above timing noise. It is the machines with USB storage,
  and every Linux machine, that were paying the twelve.

  The window is deliberately far shorter than the polling interval
  `docs/DISK_MONITORING.md` recommends, so a caller polling as advised still gets
  a fresh sweep every time. Callers needing a guaranteed-fresh one construct a
  `SmartMonitor` directly, as before.

### Changed

- The zero-access handle on `\\.\PhysicalDriveN` moved to `disk::windows_device`,
  shared by the NVMe and ATA paths. The access mask is the single detail
  unelevated operation depends on, and the two callers had no reason to state it
  twice.

## [3.2.0] - 2026-08-07

The last three fields that were `None` or a placeholder now carry readings, and
the feature job checks the targets it was missing.

### Added

- **Per-core CPU utilisation and nice time on macOS**, via
  `libc::host_processor_info`. 3.1.0 reported one aggregate parsed from `top` with
  `nice` fixed at 0.0 — the only number in that module that was a convention rather
  than a measurement. Both are now read per core, from cumulative tick counters,
  which is the same thing the Linux reader derives percentages from; so both
  platforms report an average since boot and mean the same by "user".

  3.1.0 declined this on the grounds that unrun Mach FFI is a poor bet. That
  reasoning held for a hand-written structure; it does not hold here. This is a
  `libc` call whose signature the compiler checks, and `tests/macos_readers.rs`
  runs it on `macos-latest` on every push — asserting each core's split accounts
  for that core, and that cores differ from one another, which is what fails if a
  refactor ever fills them from the average. `top` parsing remains as the fallback.

- **Current NVMe power state on Windows**, via Get Features (FID 0x02). The last
  `NvmeInfo` field still fixed at `None`.

  All three drives report state 0, which is both correct for an active drive and
  exactly what an unpopulated field looks like. Querying Temperature Threshold
  (FID 0x04) on the same path returns 0x0165 and 0x0163 — 84 °C and 82 °C, real
  over-temperature thresholds — confirming `FixedProtocolReturnData` is genuinely
  written and the zero is a reading.

### Fixed

- **The Feature combinations job checked default targets only**, so examples and
  test targets went unchecked on every feature set but `--all-features`. It now
  passes `--all-targets`, which immediately surfaced three breakages:

  - `examples/gui.rs` named `ironmonlib::gui` and `eframe` with no
    `required-features`, so `cargo check --all-targets` failed on any set without
    `gui`.
  - A `#[test]` in `platform/windows.rs` called `num_cpus::get()`. `num_cpus` is an
    optional dependency supplied by the `cli` feature, so the library's own test
    target did not build without it. It uses `std::thread::available_parallelism`
    now, which needs no dependency at all.
  - `examples/all_gpus.rs` could not infer its `HashMap` type with no vendor
    feature enabled, because every insertion sits behind a `cfg`.

## [3.1.0] - 2026-08-06

Windows NVMe drives are now read from the controller instead of from WMI, and
macOS reads CPU and memory for the first time.

### Added

- **macOS CPU and memory readers.** `stats::IronMonitor` now reads CPU utilisation,
  memory, swap, uptime and board information on macOS, by parsing `top`, `vm_stat`
  and `sysctl`. Listed as a known gap since 3.0.0 and as a false claim in the
  platform table before that.

  Two things are deliberately not measured:

  - **Per-core utilisation.** `top` reports one aggregate for the package. Cores
    are enumerated with their identity and `None` for utilisation rather than each
    receiving a copy of the average, which would read as measurement.
  - **Nice time.** No macOS command-line tool separates it. `CpuTotal::nice` is not
    an `Option`, so it is reported as 0.0 — the one number in that module which is
    a convention rather than a reading, and it is marked as such in the source.

  Both would come from `host_processor_info`. That is Mach FFI, and this code was
  written by cross-compilation from a Windows machine — an unrun `unsafe` block
  reading a structure at the wrong offset produces plausible wrong numbers, which
  is the failure this project spent 3.0.0 removing. Parsing documented textual
  output can be tested; `tests/macos_readers.rs` runs on `macos-latest` on every
  push and asserts what a reading has to satisfy to be one.

- `IronMonitor::cpu()`, `IronMonitor::memory()` and `IronMonitor::uptime()`, which read one thing
  each. `IronMonitor::snapshot()` requires every reader to succeed, so on macOS — where
  GPU, power and temperature are still unimplemented — it fails and takes the
  working readers down with it. These accessors expose what works without the rest
  having to pretend.

- `platform::macos`, parsers for `top`, `vm_stat` and `vm.swapusage` with 12 unit
  tests over captured output. Not target-gated, so they are tested on all three
  platforms rather than only on the one nobody here can run.

- **NVMe passthrough on Windows** via `DeviceIoControl` with
  `StorageDeviceProtocolSpecificProperty`, issuing Identify Controller and the
  SMART/Health log page. Fields that were `None` in 3.0.0 now carry readings:
  temperature, power-on hours, power cycles, media errors, wear, controller id,
  namespace count, NVMe version, total and unallocated capacity, data units read
  and written, host read and write commands, critical warnings, and the available
  power state table.

  Measured on this machine, unelevated:

  ```
  PhysicalDrive0  Samsung SSD 9100 PRO 4TB     52.9 °C  27 h  NVMe 2.0.0  cntlid 1
  PhysicalDrive1  Samsung SSD 990 PRO 4TB      45.9 °C  40 h  NVMe 2.0.0  cntlid 1
  PhysicalDrive2  Samsung SSD 970 EVO Plus 2TB 45.9 °C  58 h  NVMe 1.3.0  cntlid 6
  PhysicalDrive3  USB enclosure                NotSupported
  ```

- `disk::nvme_log`, parsers for the health log page and Identify Controller with
  13 unit tests over synthetic structures. They are not target-gated: the byte
  layouts are the same everywhere, so gating them to Windows would mean their tests
  ran on one of the three platforms CI covers.

### Changed

- **The passthrough needs no elevation, and the documentation saying otherwise was
  wrong.** `\\.\PhysicalDriveN` has to be opened with a desired access of *zero*;
  requesting `GENERIC_READ | GENERIC_WRITE` is what demands Administrator. 3.0.0
  scoped this work as "elevated Windows passthrough" and left the fields `None` on
  that assumption. Only the `Get-StorageReliabilityCounter` path ever needed
  elevation, and that is now the fallback for SATA and USB rather than the primary
  route for everything.
- `nvme_info()` decides whether a device is NVMe by whether the controller accepts
  the NVMe protocol, not by comparing WMI's `MediaType` string. That comparison is
  what made 3.0.0 refuse every NVMe drive in this machine before `BusType` was
  added; the device's own answer cannot drift out of sync the same way.
- Windows NVMe health is graded from the controller's critical warning bits, wear
  and remaining spare. Reliability-degraded and read-only bits are `Critical`;
  other warnings, wear at 100%, or spare below the drive's own threshold are
  `Warning`.
- `smart_info()` reports `reallocated_sectors` and `pending_sectors` as `None` on
  NVMe rather than 0. They are ATA concepts; zero would assert a count that was
  never measured.

### Fixed

- The reply payload is located from the returned descriptor rather than from the
  offset the request used. Those differ by four bytes, and reading the wrong one
  produces shifted-but-plausible data rather than an error — model strings arrived
  as `"ung SSD 9100 PRO 4TB"`, temperatures as 3 K, power-on hours as
  2139160387885137115025686659072.

## [3.0.1] - 2026-08-06

### Fixed

- **The `cli` feature did not build on its own.** `ironmon` called
  `ironmonlib::gui::run()` in the `None` arm of the command match without a
  `cfg(feature = "gui")`, so `--no-default-features --features cli` failed with five
  unresolved imports, and the arm also duplicated the `not(feature = "gui")`
  fallback that already existed twenty lines below. README has advertised `cli` as a
  standalone flag since the first release. Built without `gui`, `ironmon` with no
  subcommand now launches the TUI, which is what that fallback was written to do.

  Every CI job was green throughout, because every job enabled `gui` as well.
  `--all-features` is the one combination a user is least likely to choose, and it
  cannot catch a feature that only compiles because another supplies what it is
  missing.

- **`cargo install iron-monitor` failed on Linux.** `handle_jetson_command`
  dispatched to `handle_jetson_clocks`, `handle_nvpmodel` and `handle_swap` under
  `cfg(target_os = "linux")` alone, while all three functions are additionally gated
  on `jetson-utils`. `full` — the default feature set — includes `cli` and
  deliberately omits `jetson-utils`, so the default Linux build failed with three
  E0425s. Every published version carried it. On Linux without `jetson-utils`,
  `ironmon jetson …` now exits with a message naming the feature to rebuild with,
  matching how the non-Linux case already behaved.

  This one is why the new CI job checks combinations rather than the union:
  `--all-features` enables `jetson-utils` and never saw it, and it cannot be
  reproduced from Windows — `cli` pulls `openssl-sys`, whose build script needs
  Linux headers, so the cross-target check the project relies on stops short of it.

### Added

- CI job **Feature combinations**, checking each advertised feature in isolation on
  every push. It reads the feature list from the manifest, so a feature added later
  is covered without editing the workflow. It found the Linux `full` breakage above
  on its first run.

### Documentation

- Installation covers crates.io: `cargo install iron-monitor`, the Linux system
  packages the default GUI build needs, and the `default-features = false`
  dependency line library consumers want.
- Quick Start has a worked SMART/NVMe example — 3.0.0's headline feature shipped
  without one. It shows what the `Option` counters require of callers and states the
  Windows elevation behaviour.
- The feature flag list was missing `apple`, `cpu`, `npu`, `io`, `network` and
  `gui`.
- `ironmon` with no subcommand was documented as launching the TUI. It launches the
  GUI in a default build.

## [3.0.0] - 2026-08-06

SMART and NVMe support, and the removal of a fabrication the work uncovered.

### Added

- **`DiskDevice::smart_info()`** on Linux and Windows. Returns the drive's health
  verdict and whatever attributes the platform exposes. Verified on Windows against
  four physical drives.
- **`DiskDevice::nvme_info()`** on Linux and Windows. Identity — model, serial,
  firmware, capacity — needs no privileges. Linux additionally reads the controller
  id and namespace count from `/sys/class/nvme`, which Windows does not expose
  unelevated. Returns `NotSupported` for non-NVMe devices.
- `DiskDevice::health()` is now derived from SMART on both platforms. The Linux
  implementation previously returned `Healthy` whenever the device file existed,
  reporting "the kernel enumerated this drive" as a clean bill of health.

### Fixed

- **SMART reported fabricated readings for every drive.**
  `Get-StorageReliabilityCounter` requires elevation; unelevated it fails with
  `PermissionDenied`. That failure was swallowed by `-ErrorAction SilentlyContinue`
  and replaced with `0`, so IronMonitor reported every drive as healthy with a
  temperature of 0 °C and zero power-on hours. An access error was being presented
  as a measurement.
- **Every drive was named `PhysicalDrive0`.** `DeviceId` arrives from PowerShell as
  a JSON *string* (`"1"`), and `as_u64()` returned `None` for all of them, so the
  `.unwrap_or(0)` fallback collapsed four distinct drives into one name.
- **Health was graded from an empty scorecard.** With counters defaulting to zero,
  a drive whose data could not be read took no penalties, scored 100, and was
  declared `Good` with "100% life remaining" — a confident verdict derived from
  nothing. Scoring now requires evidence; with none, the platform's own verdict
  stands and no life estimate is published.
- **Every NVMe drive was classified as a plain SSD.** Windows answers `MediaType`
  (the medium, `"SSD"`) and `BusType` (the transport, `"NVMe"`) separately, and only
  `MediaType` was read — which then made `nvme_info()` refuse to answer for the
  drives it was written for.

### Changed — breaking

- `smart::SmartDiskInfo`'s counters are now `Option`: `temperature_celsius`,
  `power_on_hours`, `power_cycle_count`, `reallocated_sectors`, `pending_sectors`,
  `uncorrectable_errors`, `total_bytes_written`, `total_bytes_read`. `None` means
  the platform would not report it; it does not mean zero.
- `disk::NvmeInfo`'s `nvme_version`, `unallocated_capacity`, `controller_id`,
  `num_namespaces`, `power_state` and `critical_warnings` are now `Option` for the
  same reason. A `controller_id` of 0 is a real controller and a `num_namespaces`
  of 0 is a real answer; neither can stand in for "not read".
- `SmartMonitor::max_temperature()` returns `Option<u32>` rather than `0` when no
  drive reported a temperature.

## [2.1.5] - 2026-08-06

### Fixed

- **`docs/CPU_MONITORING.md` described the Windows implementation as a skeleton.**
  It called `src/silicon/windows.rs` "basic structure and skeleton" with a
  "placeholder for WMI and Performance Counter integration", and marked every
  Windows cell 🚧. The file is 644 lines across 25 functions with no TODO markers,
  and `ironmon cli cpu` returns twenty-four distinct per-core figures on a Ryzen 9
  9900X — not one average replicated, which is a defect this repository has shipped
  before. Per-core utilization corrected to ✅ on that evidence; temperature
  corrected to ❌, since `ironmon cli temperature` finds no sensors and the board
  ones need a signed kernel driver IronMonitor does not ship.
- **The same table marked macOS "✅ Complete" for a column nothing has ever
  exercised.** The crate could not build on macOS until 2.1.2. Those marks are now
  labelled unverified rather than corrected, because verifying them needs a Mac.
- The table also did not say which subsystem it describes. `src/silicon/` is the
  enhanced per-core layer; `CpuStats` / `stats::IronMonitor` is the general path and has
  no macOS implementation at all. A ✅ in one table did not imply the other worked,
  and nothing said so.

### Verified, not changed

- Every documented flag (`--format`, `--watch`, `--frame`, `--script`,
  `--writable`, `--search`) exists on the command it is shown with.
- Every documented entity id resolves: `gpu.0.power.limit` and
  `gpu.0.thermal.temperature` return measured values, and the template form
  `gpu.{n}.name` is rejected with the guidance the contract promises.
- `docs/DISK_MONITORING.md`'s "trait defined, not yet implemented" claims for SMART
  and NVMe are accurate — both are trait defaults returning `NotSupported` with no
  platform override.

## [2.1.4] - 2026-08-06

### Fixed

- **The documented commands did not exist.** The README's main usage block showed
  `ironmon cpu`, `ironmon gpu`, `ironmon memory`, `ironmon processes`, `ironmon audio`,
  `ironmon bluetooth`, `ironmon displays` and `ironmon usb`. All of these live under
  `ironmon cli`, and `displays` is `display`. Anyone following the quick-start hit
  `error: unrecognized subcommand` on their first command — while the watch-mode
  examples ten lines below used the correct form. `CLI.md` had twenty-nine such
  lines and `docs/UTILITIES.md` one more.

### Added

- A test comparing every `ironmon …` invocation in the documentation against
  `ironmon describe --commands`, the machine-readable catalog the binary generates
  from its own argument parser. Documentation is not compiled, but the binary can
  be asked what it accepts, so the two can be checked against each other. It found
  `CLI.md`, which a manual sweep of the same question had missed entirely.

## [2.1.3] - 2026-08-05

### Fixed

- **The README's platform table claimed macOS CPU and memory support that does not
  exist.** Both were marked fully supported. Neither has a reader — the claim
  survived because the crate could not build on macOS at all, so nothing ever
  contradicted it. Corrected, with the gap and the reason stated beneath the table,
  and macOS disk's I/O-counter limitation noted alongside.
- **The Contributing section listed the GUI as "planned but not yet
  implemented"** while three other sections of the same README documented how to
  run it.
- The 2.1.2 changelog entry described only the manifest bug and the CI gaps, having
  been written before the 114 compile errors, the lint pass, and the defects that
  surfaced behind them. It now records what actually shipped.

This is a documentation-only release. 2.1.2's published page carries the incorrect
table, which is the reason for shipping a patch rather than waiting.

## [2.1.2] - 2026-08-05

### Fixed

- **The crate did not build on Linux or macOS — and never had.** A missing
  `[dependencies]` header meant the CLI, TUI, GUI, remote-AI-backend, and logging
  dependencies, plus the unconditional `chrono` and `async-trait`, were all parsed
  as a continuation of `[target.'cfg(windows)'.dependencies]`. On any other
  platform the `cli`, `gui`, and `remote-backends` features enabled code whose
  crates were absent from the dependency graph, and the build failed outright with
  `cannot find crate 'crossterm'` and a dozen more like it.

  This dates to the **initial commit** (2026-01-21) and shipped in **every one of
  the eight versions published to crates.io**, while the README advertised a native
  desktop application for Windows, Linux, and macOS. It survived because
  development happened on Windows, where the manifest is correct, and because a
  section header is invisible when you are reading the dependency beneath it —
  every individual line was right.

  `cargo tree --target x86_64-unknown-linux-gnu --features full` shows it in one
  command, and now a test asks the manifest the same question on every run.

- **The GUI could not build on Linux either.** `eframe` is declared with
  `default-features = false`, which drops its windowing backends along with the
  renderer defaults. Windows and macOS each have one backend and winit finds it
  without a feature; Linux has two, winit selects neither, and the build stops at
  `compile_error!`. `x11` and `wayland` are both named now.
- **`nvidia` did not resolve on macOS.** `nvml-wrapper` was declared only in the
  Linux and Windows target sections, but a feature is not target-conditional, so
  enabling it elsewhere referenced a crate absent from the graph. It is
  cross-platform now — nvml-wrapper is a runtime loader for libnvidia-ml, so it
  compiles anywhere and finds no library where there is no driver.

- **114 compile errors in code that had never been built** — 73 on Linux, 41 on
  macOS, across roughly forty files. The manifest bug meant cargo never reached
  ironmon's own source on those platforms, so none of it had ever been checked. Most
  were mechanical (a `IronError::IoError` variant that does not exist, at 23
  sites; structs and enums whose fields and variants had been renamed under code
  that never recompiled). Several were not:

  - `motherboard/linux.rs` tested `contains("DP")` before `contains("eDP")`. Since
    `"eDP-1"` contains `"DP"`, **every internal laptop panel was reported as an
    external DisplayPort** and the eDP arm was unreachable.
  - `disk/linux.rs` indexed `parts[1]` of a `dev` file split on `':'` — a panic on
    any malformed file, sitting behind a `.unwrap_or(0)` that made it look handled.
    The major/minor pair it parsed was never read by anything.
  - `disk/macos.rs` and `gpu/intel.rs` reported measurements they never made: one
    combined `iostat` throughput figure halved into read and write, and a
    `gpu_memory: 0` meaning "shares system memory". Zero is not unknown.
  - `services.rs` borrowed `self` mutably and immutably at once; `numa/mod.rs`
    referenced a binding one line after it left scope; `process_monitor.rs` divided
    `f64` by `u64`; `hwmon/smart.rs` called `glob::glob` with no `glob` dependency.

- **`thermal.<none>` contradicted the readings beside it.** The resolver always
  enumerates cpu, gpu and motherboard and writes an `unavailable` row for each, then
  *also* emitted a summary row saying the domain enumerated nothing. Only reachable
  where no sensor reads at all, which is why the first macOS run found it and no
  Windows run could. The read-failure path still emits it, correctly — that path
  returns before pushing anything.

- **The plausibility suite encoded Windows' CPU accounting model.** It demanded
  user+system+idle sum to ~100. Linux divides by every field in `/proc/stat`, so
  nice, iowait, irq, softirq and steal are real time belonging to none of the
  three; a virtualized runner sits at 94%. The invariant that holds everywhere is
  that three shares of one total cannot exceed it.

- **The process-state set omitted `'I'`** — idle kernel thread, reported by Linux
  since 3.13 and carried by every `kworker/R-*`. The reader also fell back to `'?'`
  for an unreadable state where the rest of IronMonitor uses `'U'`.

- **102 clippy findings in never-linted Linux code**, which CI rejects under
  `-D warnings`.

### Added

- `tests/manifest_portability.rs`: every crate reachable from a feature must be
  declared in the plain `[dependencies]` table unless it is one of the three
  (`drm`, `drm-ffi`, `plist`) that are target-gated by design with call sites
  gated to match; and crates used without a `cfg` guard must not be target-gated.
  Verified against the pre-fix manifest, where it names each affected crate.

### Known gaps

- **IronMonitor does not measure CPU or memory on macOS.** There are readers for Linux
  and Windows and none for macOS: `CpuStats::new` and `MemoryStats::new` return
  empty, and `stats::IronMonitor`'s ten platform functions report `UnsupportedPlatform`
  naming `IronMonitor`, which does have working macOS paths. The crate builds,
  lints, and passes its suite there — it does not yet read hardware. Tests that
  assert something *about a reading* are gated on `platform_has_hardware_readers()`
  so the gap is named once rather than hidden behind scattered `cfg`s. Implementing
  this means sysctl and IOKit work that has to be verified on real hardware.

### Fixed — CI

The manifest bug above was invisible to development but not to CI, which had been
red on every push. These are the reasons it stayed red without anyone learning
anything from it.

- **CI never compiled the `jetson-utils` feature.** Every job ran
  `--features full`, and `full` deliberately omits it — so
  `src/utils/{swap,clocks,power_mode,security}.rs` was never checked, linted, or
  tested by any CI run. That is shipped code a user can enable, and it is the most
  safety-sensitive in the repository; the feature's own comment points at
  SECURITY.md. It had accumulated 25 clippy warnings, invisible. `jetson-utils`
  pulls in no dependencies — it only gates `cfg` — so building everything costs
  nothing. All jobs now use `--all-features`.
- **Clippy ran without `--all-targets`,** so examples and integration tests were
  never linted. That is how `examples/agent_backends.rs` came to abort on its own
  second step, unnoticed, for months.
- **Three doc tests never ran in CI:** `--features full` runs 70, `--all-features`
  runs 73, and the three it skipped did not compile.
- The documentation tests added in 2.1.1 panicked outside a git checkout, which
  would have broken `cargo test` for anyone building from the packaged tarball or a
  vendored copy. They now skip when there is no checkout to enumerate, while still
  refusing to pass vacuously inside one.

## [2.1.1] - 2026-08-05

### Fixed

- **The README rendered six broken images**, on GitHub and on the crates.io page
  for 2.1.0. Two "Screenshots" sections linked PNGs under `docs/images/` that were
  never added — only the directory's own README describing how to capture them was
  ever committed. A broken image fails silently: the markdown is valid and the
  build is green, so nothing caught it. The TUI section now embeds a real frame
  captured through the same headless renderer the tests drive, so it cannot drift
  from what the TUI actually draws; the GUI section says plainly that screenshots
  are outstanding and how to see the interface meanwhile.

### Added

- A test asserting every relative markdown link and image resolves, and a second
  asserting documentation carries no machine identifiers. The embedded TUI frame is
  real tool output, which includes the host's name — sanitizing it was a manual
  step, and manual steps are the ones skipped next time the capture is refreshed.

## [2.1.0] - 2026-08-04

Model names in this repository were frozen lists that had aged out of date. The
fix is not new names — those would age too — but reaching for the provider's own
listing wherever one exists, and saying plainly that anything still hardcoded is a
guess.

### Fixed

- **The GUI's model dropdown never actually asked hosted providers what they
  serve.** `fetch_models_async` read the API key only from the tab's text field.
  Both hosted listing endpoints require authentication, so a user with
  `ANTHROPIC_API_KEY` or `OPENAI_API_KEY` already exported — the normal case — sent
  an unauthenticated request, got a 401, received an empty list, and silently fell
  back to hardcoded names. The live-refresh path existed but could not be reached.
  The key is now resolved from the field *or* the environment, and setting a key in
  the tab drops the cached unauthenticated result so the provider is asked again.

### Changed

- **`ironmon ai manifest` no longer advertises a fixed `supported_models` list.**
  Seven export formats each carried a frozen array of model ids. Nothing consumed
  them, every one had gone stale (the OpenAI entry still listed `gpt-4o`, the
  Anthropic entry `claude-3-opus-20240229`), and the claim was wrong in principle:
  the manifest describes *tools*, so any model that calls tools in that provider's
  format can use it. Replaced with `model_discovery`, naming the provider's listing
  endpoint — which answers the question for the caller's own account and cannot
  rot. **Consumers reading `supported_models` must switch to `model_discovery`.**
- **Refreshed the model names that remain**, in the GUI's fallback list, the
  auto-detect defaults (now the named constants `DEFAULT_OPENAI_MODEL`,
  `DEFAULT_ANTHROPIC_MODEL`, `DEFAULT_GITHUB_MODEL`), the examples, and the docs.
  The GUI labels these "Not listed by provider" because that is what they are.
- **GitHub Models is no longer offered — GitHub retired it on 2026-07-30.** The
  playground, catalogue, inference API, and BYOK access are all shut down. Backend
  discovery previously treated the mere presence of `GITHUB_TOKEN` as an available
  backend; that variable is set on a great many machines for unrelated reasons (the
  `gh` CLI, CI), so those users were handed a provider guaranteed to fail, presented
  as ready to use. Discovery no longer offers it, the GUI labels it retired, and
  `BackendType::RemoteGitHub` and `DEFAULT_GITHUB_MODEL` are `#[deprecated]`. Both
  are retained so saved configurations still deserialize rather than failing to
  load.
- **Backend capability metadata was model-pinned and wrong.** `RemoteAnthropic`
  reported a 200K context and `$3.00/1M` ("Claude 3.5 Sonnet"); `RemoteOpenAI`
  reported 128K and `$5.00` ("GPT-4o pricing"). Context is now 1M for both, and the
  per-token cost is `None` — a single figure cannot express a hosted rate, which
  splits into input and output prices and varies per model. `None` is documented as
  "not known", not "free", and the discovery example now distinguishes the two
  rather than printing "Free" for a paid API.

- **The `agent_backends` example ran only two of its seven sections.** It opened by
  building `AgentConfig::new(ModelSize::Medium)` and calling it "the rule-based
  built-in backend, always available". No such backend exists — `Agent::new`
  requires one to be configured — so the example aborted on its own second step and
  everything after it was unreachable. It now uses the discovered backend, and
  reports a missing or failing backend instead of dying on it.

### Added

- Tests pinning the invariants behind all of the above: a provider shipping
  hardcoded names must have somewhere to find a credential (or those names can
  never be replaced), a local provider must never guess a model name, and no export
  format may ship a frozen model catalogue again.

## [2.0.1] - 2026-08-04

The first 2.x published to crates.io. 2.0.0 was tagged but never published: these
two fixes landed after the tag, and shipping them as 2.0.0 would have made the tag
point at code that was not what was released.

### Fixed

- **`--offline` announced a guarantee it did not enforce.** The flag is documented
  as disabling all network features; it set two environment variables and stopped.
  `consent::is_offline_mode` had no callers anywhere. A hosted backend received
  this machine's hardware inventory — including GPU UUIDs and PCI bus ids, which
  are stable device identifiers — while the tool reported that it would not.
  `Agent::ask` now refuses any backend whose `runs_on_host` is false when offline
  mode is set. The predicate is egress rather than "makes a network call", so a
  model served over loopback stays usable.
- **Two README links did not resolve.** `docs/AI_AGENT.md` was dropped by an
  earlier correction whose check only looked at the repository root, so any target
  in a subdirectory read as missing. The link checker now resolves each target
  relative to the file containing it and walks every tracked markdown file; three
  further broken links in CLI.md were found and fixed the same way.

## [2.0.0] - 2026-08-04

Tagged, not published. See 2.0.1.

A major version because five public signatures changed, not because the release is
larger than most. Under SemVer that is a major bump regardless of how unlikely the
breakage is, and this project states it adheres to SemVer — calling it 1.6.0 would
be a claim contradicted by the artifact.

### Breaking

`GpuCollection` no longer hands out references to the `Box` holding a GPU. Five
methods return the trait object directly:

| Before | After |
|---|---|
| `get(i) -> Option<&Box<dyn Gpu>>` | `get(i) -> Option<&dyn Gpu>` |
| `get_mut(i) -> Option<&mut Box<dyn Gpu>>` | `get_mut(i) -> Option<&mut (dyn Gpu + 'static)>` |
| `nvidia_gpus() -> Vec<&Box<dyn Gpu>>` | `nvidia_gpus() -> Vec<&dyn Gpu>` |
| `amd_gpus() -> Vec<&Box<dyn Gpu>>` | `amd_gpus() -> Vec<&dyn Gpu>` |
| `intel_gpus() -> Vec<&Box<dyn Gpu>>` | `intel_gpus() -> Vec<&dyn Gpu>` |

Callers that stored the result as `&Box<dyn Gpu>` need the type updated; call sites
that immediately invoke a trait method need no change, since `&Box<T>` already
auto-dereferenced. Migration is `.as_ref()` where a `Box` is genuinely wanted.

### Added — Machine-readable ontology over every reading

Every value IronMonitor reports now has a stable dotted id, a unit, and a **provenance**
saying where it came from. The three interfaces share one vocabulary rather than
three.

- `ironmon describe` — the schema: ids, units, provenance, descriptions. Touches no
  hardware, so it is identical on every machine and can be fetched and cached
  ahead of time.
- `ironmon describe --commands` — the command surface, walked out of the argument
  parser so it cannot drift from what the binary accepts.
- `ironmon describe --writable` — settings backed by a registered apply handler.
  Generated from the handler registry, so the schema cannot advertise a write the
  binary will reject.
- `ironmon get <id>` — one reading. Exits 1 for an unknown id, 2 for a known id
  with no value here, so a caller can tell "no such thing" from "nothing to
  report".
- `ironmon snapshot [--validate]` — every resolvable entity, across all ten domains.
  The count varies with the hardware present and the process table, so it is not
  quoted here.

`provenance` is the point: `measured` was sampled now, `specification` is a
published constant true of the hardware but not observed here, `derived` names its
inputs, and `unavailable` carries the reason it could not be read. Only `measured`
may be treated as a live observation. Nothing substitutes zero or a plausible
constant for a value it could not obtain, and a reading outside its declared range
is withheld rather than clamped.

### Added — Headless inspection of the TUI and GUI

Both interactive surfaces can now be read and driven without a terminal or a
display.

- `ironmon tui --frame [--tab NAME]` and `ironmon gui --frame [--tab NAME]`
- `ironmon tui --script` — `goto`, `key`, `refresh`, `capture`, `assert`, `refute`.
  Key steps go through the same handler the interactive loop calls.
- `ironmon gui --script` — the same minus `key`, since GUI tabs are addressable by
  name.

### Fixed

- The Profiles tab appeared dead. It was rendering all 19 groups; `RichText::strong()`
  resolved to the panel colour, so every `strong()` label in the GUI was invisible. The
  light theme had the same bug in white. The AI tab's reported failure has the same
  cause.
- Collapsing-header triangles (U+25BE/U+25B8) rendered as tofu — Geometric Shapes
  are not covered by the bundled emoji font — and duplicated the arrow the widget
  already draws.
- Numerous readings were constants presented as measurements: a boot time of exactly
  45 seconds whenever the real one could not be read, `min_freq = max_freq / 4`,
  Secure Boot inferred from a registry key's existence rather than its value, Apple
  GPU clock and power ceilings from a core-count table, macOS disk throughput halved
  into a fabricated read/write split, and NIC link speed divided by 1000 for any
  unrecognised unit.
- The port scanner reported `Filtered` — a specific claim that a firewall dropped
  the packet — for host-unreachable and permission-denied errors that never reached
  the host.

### Changed

- `lto = "thin"` in the release profile. Fat LTO triggers a compiler ICE on rustc
  1.97.1 for this crate, in lint-level sorting under `-C lto -C codegen-units=1`.
  Binary grows 3.6%. Restore `lto = true` once the toolchain is fixed.
- `ai_api::HardwareOntology` is superseded by `crate::ontology`. It carries no
  provenance, cannot resolve an id to a value, and no command exposes it.

## [1.5.0] - 2026-07-29

### Added — Lock-free snapshot pipeline

Hardware collection moved off the render thread entirely. A dedicated collector
thread owns every hardware handle and publishes immutable snapshots into an
`ArcSwap` slot; UI threads do a lock-free atomic load and never touch a driver.

- Independent collectors run **concurrently** within a tick, so tick cost is the
  slowest single collector rather than the sum of all of them.
- A **warm-up snapshot** is published from the collectors needing no driver setup
  (CPU, memory, system stats, disks), so first data no longer waits on GPU
  enumeration.
- `Snapshot` carries per-collector timings, making collection cost observable
  rather than guessed at.

Measured on a 3-GPU Windows host:

| | Before | After |
|---|---|---|
| Collection tick | 1184 ms serial | 338 ms concurrent |
| Process collector | 685 ms | 186 ms |
| GPU collector | 775 ms | 337 ms |
| Cold start (first data) | 8–12 s | ~192 ms |
| Frame data access | blocking driver call | 19 ns |

TUI, GUI and `ironmon record` all read from the pipeline. TUI and GUI now repaint only
when a new snapshot arrives instead of on a fixed tick.

### Added — IronWorks as the built-in inference engine

[IronWorks](https://github.com/nervosys/ironworks) is now the default backend and the
only engine ironmon ships against, reached over its OpenAI-compatible server. Every
other backend is an external provider (`BackendType::is_builtin_engine`).

### Added — CLI AI providers

`ollama`, `claude`, `codex` and `gemini` can be driven as subprocesses, detected on
`PATH`. No API key needed, since the tool is already authenticated.

`BackendType::runs_on_host` distinguishes local *inference* from a local *process*:
only `ollama` runs the model on your machine; the others relay prompts to their
vendor. Backend selection prefers on-host inference.

### Fixed — data that was fabricated or silently incomplete

- **Windows per-core CPU was the system average replicated.** `read_cpu_stats` used
  `GetSystemTimes` (system-wide) and assigned the identical value to every core, so
  a 24-core machine drew 24 identical bars that looked measured. Now uses real
  per-processor data via `NtQuerySystemInformation`.
- **Unelevated process listings omitted every SYSTEM process.** Processes whose
  `OpenProcess` failed were dropped entirely, and the plausible count hid it. They
  now emit a reduced row from the Toolhelp snapshot (315 → 439 processes observed).
- **The TUI invented memory readings** — a hardcoded 32 GB/16 GB fallback rendered
  identically to measured values.
- **Windows fan RPM was hardcoded to 1000** whenever `ActiveCooling` was true.
- **The GUI network chart plotted `(cumulative_bytes / 1MB) % 10000`** — a sawtooth
  of a running total, labelled as throughput. Now plots actual MB/s.
- **`ironmon record` sampled at the wrong rate.** It slept the full interval on top of
  ~1.2 s collection, so `--interval 1` recorded every ~2.2 s and every derived rate
  was wrong by that ratio.
- **macOS audio never classified any device as Input** (`has_output || true` made the
  flag dead).
- **vLLM requests all 404'd** — its default endpoint lacked `/v1` while discovery
  probed a different path, so it reported available but never worked.
- **GPU snapshots short-circuited on the first error**, blanking all devices when one
  failed. Now index-preserving, so a failing device keeps its slot.
- **llama.cpp was never discovered** despite being implemented; availability was
  hardcoded to `false`.

### Fixed — documentation that contradicted the code

- All 53 doc tests were failing (`use ironmon::` vs the actual crate name `ironmonlib`),
  plus six examples that had drifted from their APIs. All 70 now pass.
- The agent module documented four "Design Principles" that were each false: it
  claimed to run in a separate thread (no thread is ever spawned), to offer
  100M/500M/1B models (none are loaded), to keep all processing local (a backend is
  required, and hosted ones transmit telemetry), and to be consent-aware (no code
  path touches the consent module).
- `ask_with_timeout` ignores its timeout argument; this is now documented rather
  than implied otherwise.
- The README and `docs/AI_AGENT.md` described a rule-based offline fallback engine
  that does not exist, and linked to a missing `LOCAL_AI_BACKENDS.md`.

### Changed

- `GpuCollection::snapshot_all` queries devices concurrently; added
  `snapshot_all_partial` for index-preserving partial results.
- New `platform::windows::logical_drives` replaces a 26-letter `fs::metadata` probe
  that blocked on disconnected network drives.
- Process enumeration memoizes per-PID usernames on `(pid, creation_time)` and
  requests only `PROCESS_QUERY_LIMITED_INFORMATION`.
- Repository formatted with `cargo fmt --all`; `cargo fmt --check` had been failing.

## [1.4.0] - 2026-05-14

### Added — Hardware Profile Inspector (NVPI / XTU / Ryzen Master / nvme-cli)

A unified read-write inspector for vendor driver settings, application profiles,
and tunable hardware parameters across five subsystems (GPU, CPU, NVMe, Display,
Memory). Inspired by NVIDIA Profile Inspector, Intel XTU, AMD Ryzen Master, and
`nvme-cli`.

- **Five subsystem providers** with platform-specific surfaces:
  - **GPU**: NVML driver state (clocks, power limit, ECC, persistence), Linux
    `/sys/module/nvidia/parameters`, AMD `/sys/class/drm/card*/device/` knobs
    (DPM state, perf level, OD tables, hwmon power cap), Intel `gt_*_freq_mhz`,
    Windows display-class registry walk (~390 vendor driver overrides), full
    NVIDIA DRS binary database scan (~12k per-application profiles from
    `nvdrsdb*.bin`).
  - **CPU**: Linux cpufreq policy + governor + EPP, `intel_pstate` toggles, MSR
    `0x610` PL1/PL2 decode, Windows active power scheme + scheme enumeration via
    `PowerEnumerate`, RAPL energy domains.
  - **NVMe**: Linux `/sys/class/nvme/*` controller + namespace queue policy,
    typed Get-Features admin command (`NVME_IOCTL_ADMIN_CMD`) decoding Power
    Management, Volatile Write Cache, Number of Queues, Async Event Config,
    APST, Software Progress Marker.
  - **Display**: existing `DisplayMonitor` per-display state plus full EDID
    block decoder (manufacturer PNP code, product/serial, monitor name,
    preferred timing, DPMS flags, gamma).
  - **Memory**: SMBIOS Type 17 per-DIMM (rated vs configured speed flags
    XMP/EXPO-off conditions), plus XMP 2.0/3.0 + AMD EXPO SPD blob decoder on
    Linux (`/sys/bus/i2c/devices/*/eeprom`).
- **Apply (write) layer** with audit log:
  - `ApplyHandler` trait, `ApplyOutcome { status, message, timestamp, ... }`
  - JSON-lines audit log at `%LOCALAPPDATA%\ironmon\profile_audit.log` (Windows) /
    `$XDG_STATE_HOME/ironmon/profile_audit.log` (Linux), every attempt logged
    including refused/not-writable
  - Confirmation required (`--confirm` CLI flag, or `confirm=true` + env
    `IRONMON_ALLOW_AGENT_WRITES=1` double-gate for MCP)
  - Concrete handlers: NVIDIA persistence mode (Linux NVML), Linux cpufreq
    governor, Linux AMD `power_dpm_force_performance_level`, Linux Intel
    `gt_max_freq_mhz`, Windows `PowerSetActiveScheme`
- **Analysis surface**:
  - `ironmon profile diff <baseline.json>` — drift report between snapshots
  - `ironmon profile deviations` — settings changed from declared default,
    sorted by risk
  - `ironmon profile explain <id>` — full setting metadata with related-setting
    lookup
  - `ironmon profile active [--matched]` — running PIDs joined against NVIDIA
    DRS database
  - `ironmon profile search <query>` — substring match across all settings
  - `ironmon profile watch [--interval]` — continuous change detection
  - `ironmon profile bench` — per-provider snapshot timing
  - `ironmon profile schemes` — enumerate Windows power schemes with friendly
    names
- **Caching**: `CachedProfileInspector` with per-subsystem TTLs (NVMe 30s, GPU
  15s, Memory 60s, Display 5s, CPU 2s); process-global hit/miss counters.
- **Interfaces**:
  - 16 CLI subcommands under `ironmon profile`
  - 12 MCP tools (`list_profile_subsystems`, `get_profile_settings`,
    `search_profile_settings`, `get_active_app_profiles`, `get_profile_deviations`,
    `explain_profile_setting`, `list_writable_profile_settings`,
    `apply_profile_setting`, `benchmark_profile_providers`, plus existing ones)
  - GUI: dedicated "🛠 Profiles" tab with deviation panel, audit log tail,
    risk-color-coded settings tree, text filter, subsystem chips, cache stats
  - TUI: "Profiles" tab with subsystem strip, `[d]` toggle for deviations
    overlay
  - Prometheus exporter: `profile_groups_total{subsystem}`,
    `profile_settings_total{subsystem}`, `profile_deviations_count{risk}`,
    `profile_writable_handlers_total`, `profile_cache_hits/misses_total`
- **Examples**: `examples/profile_inspector.rs`, `examples/active_profiles.rs`
- **Tests**: 55 unit tests for the profile module (525 total in the library)
- **Verified live**: 23,500 settings across 19 device groups on a Windows
  development host with RTX 3090 Ti + Micron DDR5 + Samsung NVMe.

### Fixed

- `display::DisplayInfo::aspect_ratio()` no longer panics with divide-by-zero
  on inactive virtual displays reporting 0x0 dimensions.

## [0.3.0] - 2026-02-02

### Added
- **Audio monitoring** - Device enumeration, volume control, mute status
- **Bluetooth monitoring** - Adapter and device tracking, connection states, battery levels
- **Display monitoring** - Monitor info, resolution, refresh rate, HDR support
- **USB monitoring** - Device enumeration, speed detection, class identification

### Platform Support
- Linux: Full implementations using sysfs, PulseAudio, BlueZ, xrandr
- Windows/macOS: Stub implementations ready for platform APIs

## [0.2.0] - 2026-02-02

### Added
- **Latest AI model support** - GPT-4o, GPT-4.5, o1, o3, Claude 4 Opus/Sonnet, Gemini 2.0, Grok 3, Llama 4, Mistral Large, DeepSeek-R1/V3
- **New CLI subcommand structure** - `ironmon ai query/manifest/server` and `amon query/manifest/server`
- **MCP server** - Claude Desktop integration via `ironmon ai server` or `amon server`
- **Multi-format manifest export** - openai, anthropic, gemini, grok, llama, mistral, deepseek, mcp, jsonld formats
- **AI agent export formats** - Export tool definitions for all major AI providers

### Changed  
- CLI restructured with nested subcommands for better organization
- `amon` now mirrors `ironmon ai` subcommand structure

### Fixed
- CI badge links in README (ci.yml → build-and-push.yml)
- Crates.io badge (ironmon → iron-monitor)
- Compiler warnings for unused fields

## [0.1.0] - 2026-01-30

### Added

#### Core Features
- **Cross-platform hardware monitoring** - CPU, GPU, memory, disk, network monitoring
- **Multi-vendor GPU support** - NVIDIA (NVML), AMD (ROCm/sysfs), Intel (Level Zero)
- **Process monitoring** - System processes with GPU attribution
- **Network monitoring** - Interface stats, bandwidth tracking

#### GUI Application
- **Modern egui-based GUI** with dark/light theme support
- **Real-time dashboards** - CPU, GPU, memory, disk, network visualization
- **AI chatbot integration** - Natural language system queries
- **Data export** - JSON/CSV export functionality
- **Alert system** - Configurable threshold alerts
- **Historical data** - Time-series metric storage

#### AI Integration
- **AI Data API** - 35+ tools across 8 categories for AI system visibility
- **Observability API** - MCP-like permission system for external AI access
- **Agent engine** - Context-aware query processing
- **Tool call visualization** - See what tools the AI uses

#### Observability Module
- **System context materialization** - Structured state for AI reasoning
- **Event system** - Threshold alerts, state change detection
- **Metric collection** - Time-series with aggregation (min/max/avg/percentiles)
- **Permission system** - Capability-based access control (MCP-inspired)
- **HTTP/WebSocket server** - REST API for external access
- **Real-time streaming** - WebSocket metric/event streaming

#### Platform Support
- **Linux** - Full support (procfs, sysfs, device paths)
- **Windows** - Core monitoring (Win32 API)
- **macOS** - Basic support (IOKit)

### Security
- Added `.gitignore` patterns for sensitive files
- Capability-based permission system for API access
- Rate limiting for external API requests
- Sandbox detection for telemetry consent

---

[0.1.0]: https://github.com/nervosys/IronMonitor/releases/tag/v0.1.0
