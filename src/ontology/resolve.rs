//! Resolving ontology ids to live values.
//!
//! [`super::Ontology`] names what ironmon *can* report; this module answers what it
//! *does* report, right now, on this machine. Without it the ontology is a glossary:
//! an agent can learn that `gpu.0.thermal.temperature` exists but has no way to read
//! it.
//!
//! ## Declared vs. observed provenance
//!
//! An [`super::Entity`] declares the provenance a value is *supposed* to have. A
//! [`Reading`] carries the provenance it *actually* had when taken. These differ
//! routinely and the difference is the useful part: `gpu.0.thermal.temperature` is
//! declared `measured`, but on a machine whose driver exposes no sensor the reading
//! comes back `unavailable` with a note saying so.
//!
//! The rule this module exists to enforce is that a failed read is never dressed as
//! a successful one. There is no path here that substitutes zero, a previous sample,
//! or a plausible constant for a value that could not be obtained — every such
//! substitution this repository has shipped was indistinguishable from a real
//! reading at the point of consumption, which is precisely what a consuming agent
//! cannot afford.

use serde::{Deserialize, Serialize};

use super::{Entity, Ontology, Provenance, Unit};

/// One resolved value, with the provenance it actually had.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    /// Concrete id — `gpu.0.name`, never the `gpu.{n}.name` template.
    pub id: String,
    /// `None` whenever `provenance` is [`Provenance::Unavailable`]. A consumer must
    /// render this as unknown; it is never a zero.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<serde_json::Value>,
    /// What this reading actually is — not what the entity declares it should be.
    pub provenance: Provenance,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<Unit>,
    /// Why a value is missing, or what qualifies it. Present whenever the observed
    /// provenance differs from the declared one, so the difference is never silent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Reading {
    pub(super) fn measured(
        id: impl Into<String>,
        value: serde_json::Value,
        unit: Option<Unit>,
    ) -> Self {
        Self {
            id: id.into(),
            value: Some(value),
            provenance: Provenance::Measured,
            unit,
            note: None,
        }
    }

    pub(super) fn derived(
        id: impl Into<String>,
        value: serde_json::Value,
        unit: Option<Unit>,
    ) -> Self {
        Self {
            id: id.into(),
            value: Some(value),
            provenance: Provenance::Derived,
            unit,
            note: None,
        }
    }

    /// A value the hardware or firmware declares about itself rather than one
    /// ironmon sampled. A DIMM part number and a CPU base clock are both this: a
    /// consumer may rely on them to be stable, and may not treat them as
    /// evidence of the machine's state right now.
    pub(super) fn spec(
        id: impl Into<String>,
        value: serde_json::Value,
        unit: Option<Unit>,
    ) -> Self {
        Self {
            id: id.into(),
            value: Some(value),
            provenance: Provenance::Specification,
            unit,
            note: None,
        }
    }

    /// A value that could not be obtained. The reason is mandatory: "unavailable"
    /// without a cause is the same dead end as a fabricated number.
    pub(super) fn unavailable(
        id: impl Into<String>,
        unit: Option<Unit>,
        why: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            value: None,
            provenance: Provenance::Unavailable,
            unit,
            note: Some(why.into()),
        }
    }

    /// Whether this reading may be treated as a live observation of the hardware.
    pub fn is_observation(&self) -> bool {
        self.provenance.is_observation() && self.value.is_some()
    }
}

/// The id segments a pass runs readers for. `None` runs every reader, which is what
/// [`snapshot`] does. A scope only decides which readers run; it never changes what a
/// reader reports.
#[derive(Debug, Clone)]
pub(super) struct Scope {
    segments: Option<std::collections::BTreeSet<String>>,
    /// `None` runs readers of both tiers, which is what `snapshot` and `get` do.
    tier: Option<Tier>,
}

/// How a reader's rows behave over time, which decides how often the HTTP sampler runs it.
///
/// [`Tier::Live`] readers report what changes from moment to moment: utilization,
/// counters, temperatures, the process list, engine state. [`Tier::Inventory`] readers
/// mostly report what a machine is, and they are where a pass spends its time. A tier
/// only decides when a reader runs. It never changes what the reader reports, and a row
/// from a slower tier says how old it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    Live,
    Inventory,
}

impl Scope {
    fn all() -> Self {
        Self {
            segments: None,
            tier: None,
        }
    }

    fn of(segments: std::collections::BTreeSet<String>) -> Self {
        Self {
            segments: Some(segments),
            tier: None,
        }
    }

    fn in_tier(mut self, tier: Tier) -> Self {
        self.tier = Some(tier);
        self
    }

    /// Whether readers of this tier run in this scope.
    fn runs(&self, tier: Tier) -> bool {
        self.tier.is_none_or(|only| only == tier)
    }

    /// Whether rows of this id segment are wanted.
    pub(super) fn contains(&self, segment: &str) -> bool {
        match &self.segments {
            None => true,
            Some(segments) => segments.contains(segment),
        }
    }

    /// Whether a reader that emits these segments has to run.
    pub(super) fn wants(&self, emits: &[&str]) -> bool {
        emits.iter().any(|segment| self.contains(segment))
    }
}

/// Run every reader the scope wants, in the order a full snapshot has always used.
///
/// Each line names the segments its reader emits. They were taken from the literals in each
/// reader's source, across every `#[cfg]` branch, and from the segments of the dynamic
/// tables a reader iterates (see [`settings_segments`]). Over-declaring only runs an extra
/// reader, so a line that is too broad is harmless and one that is too narrow is a bug. The
/// order is load-bearing: the GPU
/// readers run before inference, which matches its engines' GPUs against `gpu.{n}`
/// readings, and the extended areas run before both.
fn run_readers(out: &mut Vec<Reading>, scope: &Scope) {
    run(scope, Tier::Live, &["cpu"], out, resolve_cpu);
    run(scope, Tier::Live, &["memory"], out, resolve_memory);
    // OS identity (os_info: WMI + a `ver` process + the registry on Windows) and board
    // identity (a full SMBIOS/WMI platform detection) are static, so they belong in the
    // inventory tier. Reading them live resampled all of that every two seconds and held
    // the reader lock while it ran, which is what made a `system` pass take tens of
    // seconds and stalled every other live reading behind it. Only `system.uptime` from
    // here changes; at the inventory rate its granularity is still far finer than anyone
    // reads it. The live load average and process count come from `resolve_system_summary`
    // below, which reads the cheap `SystemStats` (GetTickCount64 / GetPerformanceInfo, no
    // WMI), so the system segment still has a fast-moving live tier.
    run(scope, Tier::Inventory, &["system"], out, resolve_system);
    run(scope, Tier::Live, &["system"], out, resolve_system_summary);
    run(scope, Tier::Inventory, &["board"], out, resolve_board);
    run(scope, Tier::Live, &["gpu"], out, resolve_gpu);
    run(scope, Tier::Live, &["disk"], out, resolve_disk);
    run(scope, Tier::Live, &["network"], out, resolve_network);
    run(scope, Tier::Live, &["process"], out, resolve_process);
    run(scope, Tier::Live, &["thermal"], out, resolve_thermal);
    run(
        scope,
        Tier::Live,
        &["sensors"],
        out,
        super::live_sensors::resolve,
    );
    run(scope, Tier::Live, &["power"], out, resolve_power);
    run(scope, Tier::Live, &["power"], out, resolve_rapl);
    run(scope, Tier::Live, &["board"], out, resolve_sensors);
    run(scope, Tier::Inventory, &["board"], out, resolve_displays);
    run(
        scope,
        Tier::Inventory,
        &["system"],
        out,
        resolve_virtualization,
    );
    run(scope, Tier::Inventory, &["memory"], out, resolve_numa);
    run(scope, Tier::Inventory, &["memory"], out, resolve_ecc);
    run(scope, Tier::Inventory, &["pci"], out, resolve_pci);
    run(scope, Tier::Inventory, &["usb"], out, resolve_usb);
    run(
        scope,
        Tier::Inventory,
        &["memory"],
        out,
        resolve_memory_bandwidth,
    );
    run(scope, Tier::Inventory, &["cpu"], out, resolve_microarch);
    run(scope, Tier::Inventory, &["cpu"], out, resolve_crypto);
    run(scope, Tier::Inventory, &["board"], out, resolve_input);
    run(scope, Tier::Inventory, &["board"], out, resolve_audio);
    run(scope, Tier::Inventory, &["board"], out, resolve_cameras);
    run(scope, Tier::Inventory, &["system"], out, resolve_printers);
    run(scope, Tier::Inventory, &["system"], out, resolve_services);
    run(
        scope,
        Tier::Inventory,
        &["system"],
        out,
        resolve_kernel_params,
    );
    run(
        scope,
        Tier::Inventory,
        &["system"],
        out,
        resolve_secure_boot,
    );
    run(
        scope,
        Tier::Inventory,
        &["system"],
        out,
        resolve_boot_duration,
    );
    run(scope, Tier::Inventory, &["network"], out, resolve_bluetooth);
    run(
        scope,
        Tier::Inventory,
        &["disk"],
        out,
        resolve_storage_controllers,
    );
    run(
        scope,
        Tier::Inventory,
        &["power"],
        out,
        resolve_power_profiles,
    );
    run(scope, Tier::Inventory, &["gpu"], out, resolve_codecs);
    run(
        scope,
        Tier::Inventory,
        &settings_segments(),
        out,
        resolve_settings,
    );
    // Each area declares the segments it emits, and runs only if one is wanted.
    if scope.runs(Tier::Inventory) {
        super::extended::resolve(out, scope);
    }
    run(scope, Tier::Live, &["inference"], out, resolve_inference);
    run(scope, Tier::Live, &["agents"], out, resolve_agents);
}

fn run(
    scope: &Scope,
    tier: Tier,
    emits: &[&str],
    out: &mut Vec<Reading>,
    reader: fn(&mut Vec<Reading>),
) {
    if scope.runs(tier) && scope.wants(emits) {
        reader(out);
    }
}

/// Everything IronMonitor can currently resolve, in id order.
///
/// Entities with no resolver bound are reported as [`Provenance::Unavailable`] with
/// a note saying so, rather than omitted. An agent comparing this against
/// [`Ontology::build`] can therefore tell "this machine has no such device" apart
/// from "IronMonitor cannot read this yet" — two very different facts that an omission
/// would collapse into one.
pub fn snapshot() -> Vec<Reading> {
    pipeline(&Ontology::build(), &Scope::all())
}

/// The schema, built once per process.
///
/// Building it is the most expensive thing a request that only needs one value would
/// otherwise repeat. The schema is constant for the life of the binary, so nothing is
/// lost by sharing it.
pub fn ontology() -> &'static Ontology {
    static ONTOLOGY: std::sync::OnceLock<Ontology> = std::sync::OnceLock::new();
    ONTOLOGY.get_or_init(Ontology::build)
}

/// The envelope `ironmon snapshot --format json` prints, shared with the HTTP surface
/// so the two cannot drift.
pub fn snapshot_document(readings: &[Reading], problems: &[String]) -> serde_json::Value {
    let resolved = readings.iter().filter(|r| r.value.is_some()).count();
    serde_json::json!({
        "ontology_version": super::ONTOLOGY_VERSION,
        "resolved": resolved,
        "unavailable": readings.len() - resolved,
        "impossible": problems,
        "readings": readings,
    })
}

/// The id segment that owns `id`, when the schema declares `id` as a concrete
/// (non-template) entity. `None` for templates and undeclared ids.
pub fn owning_segment(id: &str) -> Option<String> {
    if Ontology::is_template(id) {
        return None;
    }
    ontology().template_for(id)?;
    Some(first_segment(id).to_string())
}

/// Every row whose id starts with `segment`, produced by one pass over the readers
/// that segment needs.
///
/// This is the unit the HTTP sampler works in. The scope is the union of
/// [`needed_segments`] over every entity the segment owns, so each row is the row
/// [`get`] would produce for the same id: same readers, same order, same
/// post-processing. Rows of other segments that the pass happens to produce are
/// dropped, since their own segment's pass produces them too.
pub fn sample_segment(segment: &str) -> Vec<Reading> {
    let ontology = ontology();
    let mut segments = std::collections::BTreeSet::new();
    segments.insert(segment.to_string());
    for entity in ontology
        .entities
        .values()
        .filter(|e| first_segment(&e.id) == segment)
    {
        segments.extend(needed_segments(ontology, &entity.id, entity));
    }
    close_over_consumes(&mut segments);
    pipeline(ontology, &Scope::of(segments))
        .into_iter()
        .filter(|r| first_segment(&r.id) == segment)
        .collect()
}

/// Whether a segment's readers touch none of the shared mutable static state the reader
/// lock guards (`PREV_CPU_COUNTERS`, PDH and WMI handles), and so can be sampled without
/// taking that lock, concurrently with a segment that does.
///
/// This is the single source of truth for the split; the HTTP sampler's `Lane::of` reads
/// it to decide which lane a segment runs on, so the lane a segment samples on and whether
/// it takes the lock can never disagree. Only segments whose readers do pure network or
/// file I/O qualify: `inference` polls engine endpoints over HTTP and `agents` reads
/// recording files, and `sensors` reads hwmon files and OS-owned USB HID input
/// handles. Everything else reads hardware through the shared state and must serialise.
pub fn segment_is_independent(segment: &str) -> bool {
    matches!(segment, "inference" | "agents" | "sensors")
}

/// The rows of `segment` that one tier's readers emit, range-checked and in id order.
///
/// Together with [`absence_rows`] this splits [`sample_segment`] so the two tiers can be
/// read at different rates. A live pass keeps the segments its rows are derived from.
/// Nothing reads an inventory row from the pass output, so an inventory pass needs only
/// its own segment.
pub fn sample_tier(segment: &str, tier: Tier) -> Vec<Reading> {
    let ontology = ontology();
    let mut segments = std::collections::BTreeSet::new();
    segments.insert(segment.to_string());
    if tier == Tier::Live {
        for entity in ontology
            .entities
            .values()
            .filter(|e| first_segment(&e.id) == segment)
        {
            segments.extend(needed_segments(ontology, &entity.id, entity));
        }
        close_over_consumes(&mut segments);
    }
    // The independent segments take no shared state, so they skip the reader lock and can
    // sample while a hardware segment holds it. A pass that also pulls in a shared-state
    // segment would race the collector, so the whole closure must be independent.
    let independent = tier == Tier::Live && segments.iter().all(|s| segment_is_independent(s));
    let _pass = (!independent).then(crate::pipeline::reader_pass);
    let mut out = Vec::new();
    run_readers(&mut out, &Scope::of(segments).in_tier(tier));
    gate_readings(ontology, &mut out);
    out.retain(|r| first_segment(&r.id) == segment);
    out
}

/// The rows `segment` reports for what neither tier emitted: unbound entities, and a
/// `<none>` row for a domain that produced nothing.
///
/// These are claims about both tiers together, so they cannot be made until both have
/// been read. A live pass alone would report every inventory entity as having no reader.
pub fn absence_rows(segment: &str, live: &[Reading], inventory: &[Reading]) -> Vec<Reading> {
    let ontology = ontology();
    let mut segments = std::collections::BTreeSet::new();
    segments.insert(segment.to_string());
    let scope = Scope::of(segments);
    let emitted = [live, inventory].concat();
    let mut rows = unbound_rows(ontology, &emitted, &scope);
    rows.append(&mut missing_domain_rows(ontology, &emitted, &scope));
    rows
}

/// The whole snapshot pipeline, restricted to the readers `scope` needs.
///
/// Every row a scope produces is the row a full snapshot produces for the same id:
/// the same readers run, in the same order, and the same post-processing applies.
/// A scope only decides which readers are skipped, so no id gets a value from a
/// different pass than the one a full snapshot would have made.
fn pipeline(ontology: &Ontology, scope: &Scope) -> Vec<Reading> {
    // Shares the reader lock with the background collector, so the HTTP sampler and
    // the Prometheus collector never read the same static state at once.
    let _pass = crate::pipeline::reader_pass();
    let mut out = Vec::new();
    run_readers(&mut out, scope);

    let mut unbound = unbound_rows(ontology, &out, scope);
    out.append(&mut unbound);

    let mut missing = missing_domain_rows(ontology, &out, scope);
    out.append(&mut missing);

    gate_readings(ontology, &mut out);
    out
}

/// The final checks every reading passes through, then id order.
fn gate_readings(ontology: &Ontology, out: &mut [Reading]) {
    // Last gate: a resolver must not hand an agent a number its own schema calls
    // impossible. Anything outside the declared range becomes unavailable, with the
    // offending value quoted in the note — surfaced, not swallowed, and never
    // clamped. Clamping would turn a 103% core into a plausible 100% and destroy the
    // evidence that the sampling was wrong.
    //
    // This exists because the derivation above got it wrong under load and shipped
    // an impossible percentage. The specific bug is fixed; the gate means the next
    // one degrades to "unknown, and here is why" instead of to a confident lie.
    for reading in out.iter_mut() {
        let Some(value) = reading.value.as_ref().and_then(|v| v.as_f64()) else {
            continue;
        };
        let Some(entity) = lookup_template(ontology, &reading.id) else {
            continue;
        };
        if let Some(problem) = entity.validate_range(value) {
            reading.value = None;
            reading.provenance = Provenance::Unavailable;
            reading.note = Some(format!(
                "reader produced a value the ontology rejects, so it is withheld \
                 rather than reported: {problem}"
            ));
        }
    }

    // Same shape of gate, for absences dressed as text. A reader that returns
    // "unknown" or "n/a" has told you it does not know, and passing that through
    // as `measured` hands an agent a reading that looks like an answer.
    //
    // This is a final pass rather than only a guard in the push helpers because
    // guarding the helpers did not work. `push_text` and `push_id` were fixed
    // first, on the stated reasoning that they were the only route a text value
    // could take. `push_opt` was a third route, and `pci.*.link.speed` came
    // through it as "unknown" on the next CI run. Four instances of this class
    // have now been found in four different places, which is the argument for
    // catching it where every reading is guaranteed to pass rather than where it
    // happens to be produced.
    for reading in out.iter_mut() {
        if reading.provenance == Provenance::Unavailable {
            continue;
        }
        let Some(text) = reading.value.as_ref().and_then(|v| v.as_str()) else {
            continue;
        };
        if !names_an_absence(text) {
            continue;
        }
        let quoted = text.trim().to_string();
        reading.value = None;
        reading.provenance = Provenance::Unavailable;
        reading.note = Some(format!(
            "reader returned {quoted:?}, which names an absence rather than a value, so it is reported as unavailable rather than as a reading"
        ));
    }

    out.sort_by(|a, b| a.id.cmp(&b.id));
}

/// Rows for entities no reader in `scope` produced, each with the reason.
fn unbound_rows(ontology: &Ontology, out: &[Reading], scope: &Scope) -> Vec<Reading> {
    // Anything the ontology names but nothing above produced, within the scope.
    //
    // Most of these have no resolver. Some do, and it returned early after a
    // `<prefix>.<none>` diagnostic saying why -- the processor could not be
    // identified, the service manager could not be reached. Those entities
    // used to get the note below too, "no resolver bound", which is false for
    // them: the resolver ran and gave its reason. They inherit the reason of
    // the nearest enclosing diagnostic instead.
    // A `<unreadable>` diagnostic is a declined resolver too: `gpu.<unreadable>`
    // says the GPU enumeration failed, and the GPU entities beneath it inherit
    // that error rather than "no resolver bound".
    let declined: Vec<(String, String)> = out
        .iter()
        .filter_map(|r| {
            let prefix =
                r.id.strip_suffix(".<none>")
                    .or_else(|| r.id.strip_suffix(".<unreadable>"))?;
            Some((format!("{prefix}."), r.note.clone()?))
        })
        .collect();
    let produced: std::collections::HashSet<&str> = out.iter().map(|r| r.id.as_str()).collect();
    let unbound: Vec<Reading> = ontology
        .entities
        .values()
        .filter(|e| {
            // Diagnostics are claims about the reading process, and a resolver emits
            // one only when its condition actually holds. Sweeping them in here
            // asserted the opposite of the truth: `network.<none>` appeared saying
            // "no resolver bound" in a snapshot where the network resolver had just
            // enumerated forty-five readings.
            scope.contains(first_segment(&e.id))
                && e.kind != super::EntityKind::Diagnostic
                && !Ontology::is_template(&e.id)
                && !produced.contains(e.id.as_str())
        })
        .map(|e| {
            let inherited = declined
                .iter()
                .filter(|(prefix, _)| e.id.starts_with(prefix.as_str()))
                .max_by_key(|(prefix, _)| prefix.len());
            match inherited {
                Some((_, why)) => Reading::unavailable(e.id.clone(), e.unit, why.clone()),
                None => Reading::unavailable(
                    e.id.clone(),
                    e.unit,
                    "no resolver bound on this build — the entity is defined but ironmon \
                     does not yet read it here",
                ),
            }
        })
        .collect();
    unbound
}

/// `<domain>.<none>` rows for domains in `scope` that produced nothing at all.
fn missing_domain_rows(ontology: &Ontology, out: &[Reading], scope: &Scope) -> Vec<Reading> {
    // Templated entities need the same treatment, and used to be skipped entirely on
    // the grounds that an unexpanded `disk.{n}.model` is not a fact about a machine.
    // That reasoning was wrong in a way this module exists to prevent: a domain whose
    // entities are *all* templates simply vanished from the snapshot, so an agent
    // could not tell "this machine has no disks" from "IronMonitor does not read disks".
    // Silence is the one answer a resolver must never give. A domain that produced
    // nothing gets one row saying so, keyed on the template so the id stays traceable
    // back to the schema.
    let mut missing_domains: Vec<Reading> = Vec::new();
    for domain in super::Domain::ALL {
        if !scope.contains(domain.as_str()) {
            continue;
        }
        let prefix = format!("{}.", domain.as_str());
        if out.iter().any(|r| r.id.starts_with(&prefix)) {
            continue;
        }
        let declares_any = ontology.entities.values().any(|e| e.domain == *domain);
        if declares_any {
            missing_domains.push(Reading::unavailable(
                format!("{}.<none>", domain.as_str()),
                None,
                "no instance of this domain was found and no resolver reported why; \
                 the ontology declares entities here but nothing was enumerated",
            ));
        }
    }
    missing_domains
}

/// Pairs of id segments where a reader for the first reads readings of the second from the
/// output so far.
///
/// Empty now. `resolve_inference` once matched each engine's GPU to a `gpu.{n}` by reading
/// the gpu rows out of this pass, which forced the gpu readers to run in an inference pass
/// and so put inference on the hardware lane, under the reader lock. It now matches against
/// [`cached_gpu_identity`], a snapshot the gpu readers publish out of band, so inference
/// needs none of the gpu readers in its own pass and samples on the independent lane.
const CONSUMES: &[(&str, &str)] = &[];

fn first_segment(id: &str) -> &str {
    id.split('.').next().unwrap_or(id)
}

/// The id segments whose readers must run to answer `id`: its own segment, the
/// segments of every entity it is derived from (transitively, since a derived input may
/// be derived too), and whatever [`CONSUMES`] says a segment reads from elsewhere.
fn needed_segments(
    ontology: &Ontology,
    id: &str,
    entity: &Entity,
) -> std::collections::BTreeSet<String> {
    let mut segments = std::collections::BTreeSet::new();
    segments.insert(first_segment(id).to_string());

    let mut seen = std::collections::BTreeSet::new();
    let mut pending = vec![entity];
    while let Some(current) = pending.pop() {
        if !seen.insert(current.id.as_str()) {
            continue;
        }
        for input in &current.derived_from {
            segments.insert(first_segment(input).to_string());
            if let Some(next) = ontology.template_for(input) {
                pending.push(next);
            }
        }
    }

    close_over_consumes(&mut segments);
    segments
}

/// Add every segment that a segment in `segments` reads from elsewhere, transitively.
fn close_over_consumes(segments: &mut std::collections::BTreeSet<String>) {
    loop {
        let before = segments.len();
        for (reader, read) in CONSUMES {
            if segments.contains(*reader) {
                segments.insert(read.to_string());
            }
        }
        if segments.len() == before {
            break;
        }
    }
}

/// Resolve one id. Templates are rejected: `gpu.{n}.name` is not a question that has
/// an answer, `gpu.0.name` is.
///
/// Only the readers the id needs run (see [`needed_segments`]). An id the schema does not
/// declare is refused before any reader runs, so a typo costs nothing.
pub fn get(id: &str) -> Option<Reading> {
    if Ontology::is_template(id) {
        return None;
    }
    let ontology = Ontology::build();
    let entity = ontology.template_for(id)?;
    let scope = Scope::of(needed_segments(&ontology, id, entity));
    pipeline(&ontology, &scope).into_iter().find(|r| r.id == id)
}

/// Entities the ontology declares that this build can actually resolve.
///
/// Coverage is a fact about ironmon, not about the machine, so it is worth being able
/// to ask for directly rather than inferring from a snapshot full of nulls.
pub fn coverage() -> Coverage {
    coverage_of(&snapshot())
}

/// Why no current per-core clock is reported.
///
/// Named per platform because the causes differ, and a caller deciding whether to
/// look elsewhere needs to know which one it hit. On Windows this is not a
/// missing reader: `CallNtPowerInformation` answers, and its answer is the
/// nominal clock rather than the current one — see `get_cpu_frequency`.
#[cfg(target_os = "windows")]
const FREQUENCY_ABSENT: &str = concat!(
    "Windows reports the nominal clock through CallNtPowerInformation, not the ",
    "current one — it returned the maximum unchanged for every core, so there is ",
    "no per-core reading here to report. The real figure needs the ",
    "'% Processor Performance' counter, which IronMonitor does not read yet",
);

#[cfg(not(target_os = "windows"))]
const FREQUENCY_ABSENT: &str = "no per-core clock reported";

/// Coverage of an existing snapshot.
///
/// Split out because a caller wanting both the readings and their tally must not
/// take two snapshots to get them: instance counts move between calls on a live
/// machine — a USB device is unplugged, a process exits — so two snapshots
/// legitimately differ in length. A test asserting they match was passing only
/// while the box was quiet, and failed the moment the suite got busier.
pub fn coverage_of(readings: &[Reading]) -> Coverage {
    let bound = readings.iter().filter(|r| r.value.is_some()).count();
    Coverage {
        total: readings.len(),
        resolved: bound,
        unavailable: readings.len() - bound,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coverage {
    pub total: usize,
    pub resolved: usize,
    pub unavailable: usize,
}

// ── Per-domain resolvers ─────────────────────────────────────────────────────
//
// Each pushes what it can read and an `unavailable` with a cause for what it
// cannot. None of them invent a value on failure.

fn resolve_cpu(out: &mut Vec<Reading>) {
    // Cache topology is independent of the sampling below and must still resolve
    // when the CPU reader fails, so it runs before the early return.
    resolve_cpu_cache(out);

    let stats = read_cpu_stats();

    let stats = match stats {
        Ok(s) => s,
        Err(why) => {
            out.push(Reading::unavailable(
                "cpu.total.utilization",
                Some(Unit::Percent),
                format!("the platform CPU reader failed: {why}"),
            ));
            return;
        }
    };

    out.push(Reading::derived(
        "cpu.total.utilization",
        serde_json::json!(100.0 - stats.total.idle),
        Some(Unit::Percent),
    ));
    out.push(Reading::measured(
        "cpu.total.idle",
        serde_json::json!(stats.total.idle),
        Some(Unit::Percent),
    ));
    out.push(Reading::measured(
        "cpu.cores.logical",
        serde_json::json!(stats.cores.len()),
        Some(Unit::Count),
    ));

    // Declared since the ontology was written and never resolved — the CPU stats
    // reader counts logical processors only, so nothing filled it and the entity
    // fell through to the unbound sweep. Found by
    // `tests/ontology_conformance.rs::non_nullable_entities_are_never_null`, which
    // is the whole argument for deriving tests from the schema: a declared,
    // non-nullable id that no resolver touched is invisible to a hand-written suite.
    match crate::cpu_microarch::CpuMicroarchMonitor::new().map(|m| m.report().physical_cores) {
        Ok(Some(physical)) => out.push(Reading::measured(
            "cpu.cores.physical",
            serde_json::json!(physical),
            Some(Unit::Count),
        )),
        Ok(None) => out.push(Reading::unavailable(
            "cpu.cores.physical",
            Some(Unit::Count),
            "the platform reported no physical core count distinct from the \
             logical one",
        )),
        Err(e) => out.push(Reading::unavailable(
            "cpu.cores.physical",
            Some(Unit::Count),
            format!("microarchitecture reader unavailable: {e}"),
        )),
    }

    match stats.cores.first().and_then(|c| c.model.as_deref()) {
        // An empty model string is a failed read, not a CPU without a name.
        Some(model) if !model.trim().is_empty() => push_text(out, "cpu.model", model),
        _ => out.push(Reading::unavailable(
            "cpu.model",
            Some(Unit::Text),
            "no core reported a model string",
        )),
    }

    for core in &stats.cores {
        let base = format!("cpu.core.{}", core.id);
        // Derived as `100 - idle`, matching how `cpu.total.utilization` is computed.
        // Summing user and system instead let sampling jitter push the result past
        // 100 — the per-core deltas are taken across a boundary and need not add up
        // — which produced an impossible percentage under heavy load. Deriving from
        // idle is bounded by the same value the total already trusts.
        match core.idle {
            Some(idle) => {
                // The measured input is published beside the figure derived from
                // it. It was read either way and discarding it left the
                // derivation naming an input no consumer could fetch.
                out.push(Reading::measured(
                    format!("{base}.idle"),
                    serde_json::json!(idle),
                    Some(Unit::Percent),
                ));
                out.push(Reading::derived(
                    format!("{base}.utilization"),
                    serde_json::json!(100.0 - idle),
                    Some(Unit::Percent),
                ));
            }
            // The platform exposes no per-processor times. Reporting the system
            // average here would look per-core and be one number repeated.
            _ => {
                for suffix in ["idle", "utilization"] {
                    out.push(Reading::unavailable(
                        format!("{base}.{suffix}"),
                        Some(Unit::Percent),
                        "platform exposes no per-processor times; the system-wide \
                         average is not a per-core reading",
                    ));
                }
            }
        }
        // `current` is an `Option` now; the `> 0` guard stays because a reader
        // could still produce a zero and it would mean the same thing.
        match &core.frequency {
            // Windows has no unprivileged API that reports a current clock, so
            // it multiplies the nominal maximum by the kernel's delivered
            // performance figure. That product is per-core and real, and it is
            // not a direct reading -- publishing it as `Measured` would put a
            // specification behind a measurement's provenance, which is the
            // thing the reader below it was rewritten to stop doing.
            Some(f) if f.current.is_some_and(|c| c > 0) && f.current_is_derived => {
                out.push(Reading::derived(
                    format!("{base}.frequency"),
                    serde_json::json!(f.current),
                    Some(Unit::Megahertz),
                ))
            }
            Some(f) if f.current.is_some_and(|c| c > 0) => out.push(Reading::measured(
                format!("{base}.frequency"),
                serde_json::json!(f.current),
                Some(Unit::Megahertz),
            )),
            _ => out.push(Reading::unavailable(
                format!("{base}.frequency"),
                Some(Unit::Megahertz),
                FREQUENCY_ABSENT,
            )),
        }
        // The rated maximum, which the Windows reader multiplies by delivered
        // performance to get the figure above -- so it is published rather than
        // discarded, and `cpu.core.{n}.frequency` names it as its input.
        //
        // `push_spec_opt`, not `push_opt`: this is a rated figure the firmware
        // states, not one ironmon measured. It was published as `measured` on
        // every row while the entity beside it declared `Specification` -- the
        // only entity in the ontology whose rows over-claimed their own
        // declaration.
        push_spec_opt(
            out,
            format!("{base}.frequency.max"),
            core.frequency
                .as_ref()
                .and_then(|f| f.max)
                .map(|v| serde_json::json!(v)),
            Some(Unit::Megahertz),
            "platform reports no rated maximum for this core",
        );
        // Deliberately not derived from the maximum: a minimum is a distinct
        // property, and dividing the maximum by four produced a plausible number
        // that was not one.
        out.push(Reading::unavailable(
            format!("{base}.frequency.min"),
            Some(Unit::Megahertz),
            "platform exposes no minimum core frequency; it is not inferable from \
             the maximum",
        ));
    }
}

fn resolve_memory(out: &mut Vec<Reading>) {
    // Slot topology is read from SMBIOS and is independent of the usage figures
    // below, so it runs first and still resolves if those fail.
    resolve_memory_dimms(out);

    let stats = match read_memory_stats() {
        Ok(s) => s,
        Err(why) => {
            for (id, unit) in [
                ("memory.total", Unit::Bytes),
                ("memory.used", Unit::Bytes),
                ("memory.utilization", Unit::Percent),
            ] {
                out.push(Reading::unavailable(
                    id,
                    Some(unit),
                    format!("the platform memory reader failed: {why}"),
                ));
            }
            return;
        }
    };

    // Core readers work in KB; the ontology declares bytes.
    let total = stats.ram.total.saturating_mul(1024);
    let used = stats.ram.used.saturating_mul(1024);
    out.push(Reading::measured(
        "memory.total",
        serde_json::json!(total),
        Some(Unit::Bytes),
    ));
    out.push(Reading::measured(
        "memory.used",
        serde_json::json!(used),
        Some(Unit::Bytes),
    ));
    match total {
        0 => out.push(Reading::unavailable(
            "memory.utilization",
            Some(Unit::Percent),
            "total memory reported as zero, so a percentage has no denominator",
        )),
        t => out.push(Reading::derived(
            "memory.utilization",
            serde_json::json!((used as f64 / t as f64) * 100.0),
            Some(Unit::Percent),
        )),
    }

    // Three outcomes, and until 6.0.0 the type could only express two.
    //
    // A platform that did not report swap and a machine with no swap both
    // arrived here as `0`, and both were published as the definite statement
    // "no swap or pagefile configured". Now `None` says the first and `Some(0)`
    // the second, which is the same distinction this module makes everywhere
    // else and could not make for its own swap rows.
    match stats.swap.total {
        None => {
            for id in ["memory.swap.total", "memory.swap.used"] {
                out.push(Reading::unavailable(
                    id,
                    Some(Unit::Bytes),
                    "the platform did not report swap, so whether this machine has any is unknown",
                ));
            }
        }
        Some(0) => {
            for id in ["memory.swap.total", "memory.swap.used"] {
                out.push(Reading::unavailable(
                    id,
                    Some(Unit::Bytes),
                    "no swap or pagefile configured",
                ));
            }
        }
        Some(total_kb) => {
            out.push(Reading::measured(
                "memory.swap.total",
                serde_json::json!(total_kb.saturating_mul(1024)),
                Some(Unit::Bytes),
            ));
            match stats.swap.used {
                Some(used_kb) => out.push(Reading::measured(
                    "memory.swap.used",
                    serde_json::json!(used_kb.saturating_mul(1024)),
                    Some(Unit::Bytes),
                )),
                None => out.push(Reading::unavailable(
                    "memory.swap.used",
                    Some(Unit::Bytes),
                    "the platform reported a swap total and no used figure",
                )),
            }
        }
    }
}

fn resolve_system(out: &mut Vec<Reading>) {
    match crate::os_info::OsInfoMonitor::new() {
        Ok(monitor) => {
            let info = monitor.info();
            push_text(out, "system.os.name", &info.os_name);
            push_id(out, "system.os.build", &info.os_build);
            // Read by `os_info` since long before the ontology named them.
            push_text(out, "system.hostname", &info.hostname);
            push_text(out, "system.os.version", &info.os_version);
            push_text(out, "system.kernel.version", &info.kernel_version);
            push_id(out, "system.architecture", &info.architecture);
            match info.uptime_seconds {
                Some(secs) => out.push(Reading::measured(
                    "system.uptime",
                    serde_json::json!(secs),
                    Some(Unit::Seconds),
                )),
                None => out.push(Reading::unavailable(
                    "system.uptime",
                    Some(Unit::Seconds),
                    "the platform's uptime source could not be read",
                )),
            }
        }
        Err(e) => {
            for (id, unit) in [
                ("system.os.name", Unit::Text),
                ("system.os.build", Unit::Identifier),
                ("system.uptime", Unit::Seconds),
            ] {
                out.push(Reading::unavailable(
                    id,
                    Some(unit),
                    format!("OS info reader failed: {e}"),
                ));
            }
        }
    }
}

/// System-wide summary figures for an overview card: load average and the total
/// process count. Each comes from a different field of the same reader, so one
/// being absent does not withhold the other; a value a platform does not provide
/// is unavailable with its reason, never a zero.
///
/// An active-connection count is deliberately not here yet: the only connection
/// reader enriches every socket with its owning process name (an `OpenProcess`
/// per row), which is far too slow for a live reading. A cheap count — the socket
/// tables' row counts with no per-row enrichment — is a separate change.
fn resolve_system_summary(out: &mut Vec<Reading>) {
    const LOAD_IDS: [&str; 3] = [
        "system.load_average.1m",
        "system.load_average.5m",
        "system.load_average.15m",
    ];
    // Load average and the process total both come from SystemStats.
    match crate::system_stats::SystemStats::new() {
        Ok(stats) => {
            match stats.load_average {
                Some(load) => {
                    for (id, value) in LOAD_IDS
                        .into_iter()
                        .zip([load.one, load.five, load.fifteen])
                    {
                        out.push(Reading::measured(id, serde_json::json!(value), None));
                    }
                }
                None => {
                    for id in LOAD_IDS {
                        out.push(Reading::unavailable(
                            id,
                            None,
                            "this platform reports no load average",
                        ));
                    }
                }
            }
            match stats.total_processes {
                Some(n) => out.push(Reading::measured(
                    "system.processes.total",
                    serde_json::json!(n),
                    Some(Unit::Count),
                )),
                None => out.push(Reading::unavailable(
                    "system.processes.total",
                    Some(Unit::Count),
                    "this platform does not report a process total here",
                )),
            }
        }
        Err(e) => {
            for id in LOAD_IDS {
                out.push(Reading::unavailable(
                    id,
                    None,
                    format!("system stats reader failed: {e}"),
                ));
            }
            out.push(Reading::unavailable(
                "system.processes.total",
                Some(Unit::Count),
                format!("system stats reader failed: {e}"),
            ));
        }
    }
}

fn resolve_board(out: &mut Vec<Reading>) {
    match detect_board() {
        Some(board) => {
            push_text(out, "board.model", &board.hardware.model);
            match &board.hardware.module {
                Some(m) => push_text(out, "board.manufacturer", m),
                None => out.push(Reading::unavailable(
                    "board.manufacturer",
                    Some(Unit::Text),
                    "SMBIOS reported no baseboard manufacturer",
                )),
            }
        }
        None => {
            for id in ["board.model", "board.manufacturer"] {
                out.push(Reading::unavailable(
                    id,
                    Some(Unit::Text),
                    "no board detection on this platform",
                ));
            }
        }
    }

    resolve_firmware(out);
    resolve_tpm(out);
}

fn resolve_firmware(out: &mut Vec<Reading>) {
    const IDS: [&str; 3] = [
        "board.firmware.vendor",
        "board.firmware.product",
        "board.firmware.boot_mode",
    ];

    let inventory = match crate::firmware::FirmwareInventory::new() {
        Ok(i) => i,
        Err(e) => {
            for id in IDS {
                out.push(Reading::unavailable(
                    id,
                    Some(Unit::Text),
                    format!("firmware inventory unavailable: {e}"),
                ));
            }
            return;
        }
    };

    match inventory.system_vendor() {
        Some(vendor) => push_text(out, "board.firmware.vendor", vendor),
        None => out.push(Reading::unavailable(
            "board.firmware.vendor",
            Some(Unit::Text),
            "the firmware did not report a system vendor",
        )),
    }
    match inventory.system_product() {
        Some(product) => push_text(out, "board.firmware.product", product),
        None => out.push(Reading::unavailable(
            "board.firmware.product",
            Some(Unit::Text),
            "the firmware did not report a product name",
        )),
    }
    push_id(
        out,
        "board.firmware.boot_mode",
        &format!("{:?}", inventory.boot_mode()).to_lowercase(),
    );

    for (i, entry) in inventory.items().iter().enumerate() {
        push_id(
            out,
            format!("board.firmware.{i}.component"),
            &format!("{:?}", entry.component).to_lowercase(),
        );
        match &entry.version {
            Some(version) => push_text(out, format!("board.firmware.{i}.version"), version),
            None => out.push(Reading::unavailable(
                format!("board.firmware.{i}.version"),
                Some(Unit::Text),
                "the firmware source did not report a version",
            )),
        }
    }
}

fn resolve_tpm(out: &mut Vec<Reading>) {
    const DETAIL_IDS: [&str; 4] = [
        "board.tpm.version",
        "board.tpm.manufacturer",
        "board.tpm.status",
        "board.tpm.measured_boot",
    ];

    let monitor = match crate::tpm::TpmMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            // Not knowing whether a TPM exists is different from knowing there is
            // none, so `present` goes unavailable here rather than false.
            out.push(Reading::unavailable(
                "board.tpm.present",
                None,
                format!("TPM enumeration failed: {e}"),
            ));
            for id in DETAIL_IDS {
                out.push(Reading::unavailable(
                    id,
                    None,
                    format!("TPM enumeration failed: {e}"),
                ));
            }
            return;
        }
    };

    // A successful enumeration that found nothing is a reading: this machine has
    // no TPM. That is exactly the case `present` exists to state.
    out.push(Reading::measured(
        "board.tpm.present",
        serde_json::json!(monitor.has_tpm()),
        None,
    ));

    let Some(tpm) = monitor.tpm() else {
        for id in DETAIL_IDS {
            out.push(Reading::unavailable(
                id,
                None,
                "no TPM present on this machine",
            ));
        }
        return;
    };

    // `Unknown` on either of these is the reader having failed to determine the
    // value, not the device reporting "unknown". Passing it through as a measured
    // identifier would let an agent conclude a TPM's state had been established
    // when it had not — and for a security property that is the wrong way to be
    // wrong. Presence is separately reported above and stays true either way.
    use crate::tpm::{TpmStatus, TpmVersion};
    match tpm.version {
        TpmVersion::Unknown => out.push(Reading::unavailable(
            "board.tpm.version",
            Some(Unit::Identifier),
            "a TPM is present but its specification version could not be determined",
        )),
        v => push_id(out, "board.tpm.version", &format!("{v:?}").to_lowercase()),
    }
    // An empty manufacturer here is a privilege boundary, not a silent device,
    // and `push_text` would have said "reader returned an empty string" -- a
    // reason that names the reader's disappointment rather than the cause.
    //
    // The chip vendor is published by `Win32_Tpm.ManufacturerIdTxt`, which
    // answers "Access denied" on an ordinary account. The device node beside it
    // *does* carry a `Manufacturer`, and on this machine it reads "(Standard)":
    // the driver provider, not the silicon vendor. Publishing that would be the
    // same category error as reporting a root hub's PCI ids as USB ones.
    if tpm.manufacturer.trim().is_empty() {
        out.push(Reading::unavailable(
            "board.tpm.manufacturer",
            Some(Unit::Identifier),
            "the TPM's manufacturer is published only by `Win32_Tpm`, which requires elevation; the security device node carries a driver provider rather than the chip vendor",
        ));
    } else {
        push_text(out, "board.tpm.manufacturer", &tpm.manufacturer);
    }
    match tpm.status {
        TpmStatus::Unknown => out.push(Reading::unavailable(
            "board.tpm.status",
            Some(Unit::Identifier),
            "a TPM is present but whether it is enabled could not be determined",
        )),
        s => push_id(out, "board.tpm.status", &format!("{s:?}").to_lowercase()),
    }
    // `None` here is not `false`. On Windows the positive comes from a Measured
    // Boot log and the negative cannot be evidenced at all; on macOS nothing is
    // consulted. Publishing a measured `false` would tell a security check that
    // integrity measurement is off, which is a claim this crate cannot make.
    push_opt(
        out,
        "board.tpm.measured_boot".to_string(),
        tpm.measured_boot.map(|b| serde_json::json!(b)),
        None,
        concat!(
            "a TPM is present but whether platform integrity measurements ",
            "are active could not be established"
        ),
    );
}

fn resolve_virtualization(out: &mut Vec<Reading>) {
    const IDS: [&str; 4] = [
        "system.virtualization.platform",
        "system.virtualization.hypervisor",
        "system.virtualization.detection_method",
        "system.virtualization.hardware_support",
    ];

    let monitor = match crate::virtualization::VirtMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            for id in IDS {
                out.push(Reading::unavailable(
                    id,
                    None,
                    format!("virtualization detection unavailable: {e}"),
                ));
            }
            return;
        }
    };

    let hypervisor = monitor.hypervisor();

    // Hyper-V used to be the one case IronMonitor could not call: with
    // virtualization-based security on — the Windows 11 default — the host OS
    // runs as the Hyper-V *root partition*, so CPUID reports "Microsoft Hv" on a
    // bare-metal workstation exactly as it does inside a guest. 3.7.0 reported
    // this entity as unavailable rather than guess, because it is the entity an
    // agent consults before trusting every other reading.
    //
    // 3.10.0 reads the partition privilege mask from CPUID leaf 0x40000003, which
    // answers it: only a root partition holds CreatePartitions and CpuManagement.
    // The special case below is now just the ordinary determination.
    let is_hyperv = matches!(
        hypervisor.as_ref().map(|h| &h.hypervisor),
        Some(crate::virtualization::Hypervisor::HyperV)
    );

    // Bare metal is a determination only when both questions were answered "no".
    // It used to be the fallback for every case, so a VM check that could not
    // read its signals (non-x86 with no DMI, or a platform with no container
    // check) was published as a determined bare_metal.
    let is_container = monitor.is_container();
    let is_vm = monitor.is_virtual_machine();
    match (is_container, is_vm) {
        (Some(true), _) => push_id(out, "system.virtualization.platform", "container"),
        (_, Some(true)) => push_id(out, "system.virtualization.platform", "virtual_machine"),
        (Some(false), Some(false)) => push_id(out, "system.virtualization.platform", "bare_metal"),
        (None, _) | (_, None) => {
            let reason = if is_vm.is_none() {
                "neither CPUID nor DMI could be read to tell whether this is a virtual machine"
            } else {
                "container detection is not implemented on this platform, so bare metal \
                 cannot be told apart from a container"
            };
            out.push(Reading::unavailable(
                "system.virtualization.platform",
                Some(Unit::Identifier),
                reason,
            ));
        }
    }

    match hypervisor {
        Some(h) => {
            push_id(
                out,
                "system.virtualization.hypervisor",
                &format!("{:?}", h.hypervisor).to_lowercase(),
            );
            push_text(
                out,
                "system.virtualization.detection_method",
                &h.detection_method,
            );
        }
        None => {
            out.push(Reading::unavailable(
                "system.virtualization.hypervisor",
                Some(Unit::Identifier),
                "no hypervisor detected",
            ));
            out.push(Reading::unavailable(
                "system.virtualization.detection_method",
                Some(Unit::Text),
                "no hypervisor was detected, so no detection method applied",
            ));
        }
    }

    // A running hypervisor masks the virtualization bits from CPUID, so a `false`
    // here under one means "not visible", not "not supported" — reporting it would
    // tell an agent this CPU cannot virtualize while it is actively virtualizing.
    match monitor.cpu_capabilities() {
        Some(c) if !is_hyperv => out.push(Reading::measured(
            "system.virtualization.hardware_support",
            serde_json::json!(c.hardware_virt),
            None,
        )),
        Some(_) => out.push(Reading::unavailable(
            "system.virtualization.hardware_support",
            None,
            "a hypervisor is masking the CPU virtualization bits from CPUID; \
             absence here would not mean the hardware lacks them",
        )),
        None => out.push(Reading::unavailable(
            "system.virtualization.hardware_support",
            None,
            "the platform did not report CPU virtualization capabilities",
        )),
    }
}

fn resolve_numa(out: &mut Vec<Reading>) {
    let monitor = match crate::numa::NumaMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            for id in ["memory.numa.nodes", "memory.numa.is_numa"] {
                out.push(Reading::unavailable(
                    id,
                    None,
                    format!("NUMA topology unavailable: {e}"),
                ));
            }
            return;
        }
    };

    let summary = monitor.summary();
    out.push(Reading::measured(
        "memory.numa.nodes",
        serde_json::json!(summary.node_count),
        Some(Unit::Count),
    ));
    out.push(Reading::measured(
        "memory.numa.is_numa",
        serde_json::json!(summary.is_numa),
        None,
    ));

    for node in monitor.nodes() {
        let base = format!("memory.numa.{}", node.id);
        // `None` is not a node with no processors. A count of zero is published
        // only when the reader established there are none.
        push_opt(
            out,
            format!("{base}.cpus"),
            node.cpus.as_ref().map(|c| serde_json::json!(c.len())),
            Some(Unit::Count),
            "this node's processor list was not read: this platform's reader does not map processors to NUMA nodes here, or the node's cpulist could not be read",
        );
        push_opt(
            out,
            format!("{base}.memory"),
            // `> 0` was standing in for "was it read", which the type now
            // answers directly; a node genuinely reporting 0 bytes is a
            // reading and is published as one.
            node.memory_total_bytes.map(|b| serde_json::json!(b)),
            Some(Unit::Bytes),
            "the platform reported no memory total for this node",
        );
    }
}

fn resolve_ecc(out: &mut Vec<Reading>) {
    const IDS: [&str; 3] = [
        "memory.ecc.active",
        "memory.ecc.correctable_errors",
        "memory.ecc.uncorrectable_errors",
    ];

    let monitor = match crate::edac::EdacMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            // On Windows and macOS there is no EDAC equivalent IronMonitor reads, so
            // this is the common path. The note says so rather than implying the
            // machine has no ECC — which would be a claim about the hardware
            // rather than about the reader.
            for id in IDS {
                out.push(Reading::unavailable(
                    id,
                    None,
                    format!("no ECC error reporting interface available here: {e}"),
                ));
            }
            return;
        }
    };

    let overview = monitor.overview();
    if overview.total_controllers == 0 {
        for id in IDS {
            out.push(Reading::unavailable(
                id,
                None,
                "no memory controller exposed ECC reporting; the platform interface \
                 exists but enumerated nothing",
            ));
        }
        return;
    }

    // `ecc_active` is `None` when no controller was read; that is unknown, not off.
    match overview.ecc_active {
        Some(active) => out.push(Reading::measured(
            "memory.ecc.active",
            serde_json::json!(active),
            None,
        )),
        None => out.push(Reading::unavailable(
            "memory.ecc.active",
            None,
            "no memory controller was read, so ECC state is unknown",
        )),
    }
    // `measured` only when there is something measured.
    //
    // **The compiler cannot catch this one.** `serde_json::json!` accepts an
    // `Option` and renders `None` as `null`, so writing the totals straight
    // through would produce a reading with `provenance: measured` and a null
    // value — a claimed observation of nothing, through the very field that
    // exists to keep claims honest. The totals are `None` whenever any
    // controller's counter could not be read.
    match overview.total_ce {
        Some(count) => out.push(Reading::measured(
            "memory.ecc.correctable_errors",
            serde_json::json!(count),
            Some(Unit::Count),
        )),
        None => out.push(Reading::unavailable(
            "memory.ecc.correctable_errors",
            Some(Unit::Count),
            "a memory controller's correctable-error counter could not be read;              a total over partly-unknown inputs would understate it",
        )),
    }
    match overview.total_ue {
        Some(count) => out.push(Reading::measured(
            "memory.ecc.uncorrectable_errors",
            serde_json::json!(count),
            Some(Unit::Count),
        )),
        None => out.push(Reading::unavailable(
            "memory.ecc.uncorrectable_errors",
            Some(Unit::Count),
            "a memory controller's uncorrectable-error counter could not be read;              a total over partly-unknown inputs would understate it",
        )),
    }
}

fn resolve_pci(out: &mut Vec<Reading>) {
    let monitor = match crate::pci_devices::PciDeviceMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            out.push(Reading::unavailable(
                "pci.<none>",
                None,
                format!("PCI enumeration failed: {e}"),
            ));
            return;
        }
    };
    if monitor.devices().is_empty() {
        out.push(Reading::unavailable(
            "pci.<none>",
            None,
            "no PCI devices enumerated on this machine",
        ));
        return;
    }

    let mut unlocated = 0usize;
    for dev in monitor.devices() {
        // No bus address means no `pci.<address>` key. Such a device is counted
        // under `pci.<unlocated>` below, not published under a made-up one.
        let Some(address) = dev.address.as_deref() else {
            unlocated += 1;
            continue;
        };
        let base = format!("pci.{}", id_segment(address));
        push_text(out, format!("{base}.vendor"), &dev.vendor_name);
        push_text(out, format!("{base}.device"), &dev.device_name);
        match &dev.class {
            Some(class) => push_id(
                out,
                format!("{base}.class"),
                &format!("{class:?}").to_lowercase(),
            ),
            None => out.push(Reading::unavailable(
                format!("{base}.class"),
                Some(Unit::Identifier),
                PCI_CLASS_UNREAD_WHY,
            )),
        }
        push_opt(
            out,
            format!("{base}.driver"),
            (!dev.driver.trim().is_empty()).then(|| serde_json::json!(dev.driver)),
            Some(Unit::Text),
            "no driver is bound to this device",
        );

        match &dev.link_info {
            Some(link) => {
                for (suffix, value) in [
                    ("link.width", Some(link.width.as_str())),
                    ("link.max_width", link.max_width.as_deref()),
                    ("link.speed", Some(link.speed.as_str())),
                    ("link.max_speed", link.max_speed.as_deref()),
                ] {
                    push_opt(
                        out,
                        format!("{base}.{suffix}"),
                        value
                            .filter(|v| !v.trim().is_empty())
                            .map(|v| serde_json::json!(v)),
                        Some(Unit::Identifier),
                        "the device did not report this link property",
                    );
                }
            }
            None => {
                for suffix in [
                    "link.width",
                    "link.max_width",
                    "link.speed",
                    "link.max_speed",
                ] {
                    out.push(Reading::unavailable(
                        format!("{base}.{suffix}"),
                        Some(Unit::Identifier),
                        "Windows populates the PCIe link properties on the device \
                         node for endpoints only. Bridges, switch ports and host \
                         bridges carry none, and neither do devices that are not \
                         PCIe at all; this is one of those. Measured on a 64-device \
                         host: 23 carry the properties, and IronMonitor reports all 23",
                    ));
                }
            }
        }

        // Linux writes -1 for "no affinity"; the reader turns it into `None`
        // rather than hand an agent a node number that does not exist.
        push_opt(
            out,
            format!("{base}.numa_node"),
            dev.numa_node.map(|n| serde_json::json!(n)),
            Some(Unit::Count),
            "the platform reports no NUMA affinity for this device",
        );
    }

    // Announced rather than dropped: a machine whose devices lack a bus address
    // has them, and "no PCI devices" would be the wrong thing to say about it.
    if unlocated > 0 {
        out.push(Reading::unavailable(
            "pci.<unlocated>",
            None,
            format!(
                concat!(
                    "{} PCI device(s) have no bus address recorded, so they have no ",
                    "pci.<address> key and are not listed; the platform recorded no bus ",
                    "location for them"
                ),
                unlocated
            ),
        ));
    }
}

/// Why `pci.<address>.class` is absent: the platform gave no class register.
const PCI_CLASS_UNREAD_WHY: &str = concat!(
    "the PCI class was not read for this device. Linux reads it from the class file, ",
    "Windows from the CC_ entry in the device's hardware IDs, and macOS does not expose ",
    "a class register"
);

fn resolve_usb(out: &mut Vec<Reading>) {
    let monitor = match crate::usb::UsbMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            out.push(Reading::unavailable(
                "usb.<none>",
                None,
                format!("USB enumeration failed: {e}"),
            ));
            return;
        }
    };
    if monitor.devices().is_empty() {
        out.push(Reading::unavailable(
            "usb.<none>",
            None,
            "no USB devices enumerated on this machine",
        ));
        return;
    }

    for dev in monitor.devices() {
        // The device's own path, not enumeration order and not bus-and-port.
        //
        // This used to be `{bus_number}_{port_number}` with a comment arguing
        // that an index would repoint every id when an unrelated device was
        // unplugged -- and the Windows reader filled those two fields with `0`
        // and the index. Bus and port cannot fix it either: of this machine's
        // 41 USB nodes only 14 have a hub and port Windows reports, and the
        // composite-device interfaces share their parent's location, so the
        // ids would have been stable and collided. `UsbDevice::address` is the
        // platform's own device path, which is unique and moves only with the
        // device.
        let base = format!("usb.{}", id_segment(&dev.address));
        push_opt(
            out,
            format!("{base}.product"),
            dev.product
                .as_ref()
                .or(dev.description.as_ref())
                .map(|p| serde_json::json!(p)),
            Some(Unit::Text),
            "the device publishes no product string",
        );
        push_opt(
            out,
            format!("{base}.manufacturer"),
            dev.manufacturer.as_ref().map(|m| serde_json::json!(m)),
            Some(Unit::Text),
            "the device publishes no manufacturer string",
        );
        // A root hub's PnP id carries no VID_ or PID_ at all, so these were
        // published as the identifier "0000" — a value indistinguishable from a
        // device that reports it.
        push_opt(
            out,
            format!("{base}.vendor_id"),
            dev.vendor_id.map(|v| serde_json::json!(format!("{v:04x}"))),
            Some(Unit::Identifier),
            "this entry carries no USB vendor id; root hubs and virtual devices have none",
        );
        push_opt(
            out,
            format!("{base}.product_id"),
            dev.product_id
                .map(|p| serde_json::json!(format!("{p:04x}"))),
            Some(Unit::Identifier),
            "this entry carries no USB product id; root hubs and virtual devices have none",
        );
        // `Unknown` on either of these is the descriptor not having been read, not
        // a device that identifies itself as unknown. Third occurrence of this
        // shape in one sweep, which is why it is called out in the handoff.
        use crate::usb::{UsbDeviceClass, UsbSpeed};
        match dev.class {
            UsbDeviceClass::Unknown => out.push(Reading::unavailable(
                format!("{base}.class"),
                Some(Unit::Identifier),
                concat!(
                    "no class was recorded for this node: no device-descriptor ",
                    "class, no interface class, and no hub identifier, in ",
                    "either its hardware or its compatible ids. The usual cases ",
                    "are a composite parent, which declares class 00 to say the ",
                    "class is defined per interface and leaves its interfaces to ",
                    "answer, and a node enumerated on another bus -- a USBSTOR ",
                    "disk or a USB4 router -- which has no USB device descriptor ",
                    "to declare one from"
                ),
            )),
            c => push_id(
                out,
                format!("{base}.class"),
                &format!("{c:?}").to_lowercase(),
            ),
        }
        match dev.speed {
            UsbSpeed::Unknown => out.push(Reading::unavailable(
                format!("{base}.speed"),
                Some(Unit::Identifier),
                concat!(
                    "no hub reported a negotiated speed for this device. The ",
                    "speed is a property of a link, so a node that sits on no ",
                    "upstream hub port has none to report -- a root hub is the ",
                    "usual case, and reporting one for it would be describing a ",
                    "link that does not exist. A device on a bus this reader ",
                    "does not walk reaches the same answer by a different route"
                ),
            )),
            s => push_id(
                out,
                format!("{base}.speed"),
                &format!("{s:?}").to_lowercase(),
            ),
        }
    }
}

fn resolve_memory_dimms(out: &mut Vec<Reading>) {
    const PER_SLOT: [&str; 10] = [
        "capacity",
        "speed",
        "configured_speed",
        "type",
        "manufacturer",
        "part_number",
        "ecc",
        "data_width",
        "total_width",
        "voltage",
    ];

    let monitor = match crate::memory_topology::MemoryTopologyMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            out.push(Reading::unavailable(
                "memory.dimm.0.locator",
                Some(Unit::Text),
                format!("memory topology unavailable: {e}"),
            ));
            return;
        }
    };

    for (i, dimm) in monitor.topology().dimms.iter().enumerate() {
        let base = format!("memory.dimm.{i}");
        push_spec_text(out, format!("{base}.locator"), &dimm.locator);
        // Firmware-declared like the rest of the cluster: the board says the
        // slot is filled, and ironmon did not look inside the case.
        push_spec_opt(
            out,
            format!("{base}.populated"),
            dimm.populated.map(|p| serde_json::json!(p)),
            None,
            concat!(
                "nothing the platform reported establishes whether this slot holds a ",
                "module: no size could be read, and no status or part number says"
            ),
        );

        // An empty slot is a real slot with nothing in it. Reporting zeros for its
        // capacity and speed would describe a module of no size running at no
        // speed, which is not what the board is telling us.
        if dimm.populated == Some(false) {
            for suffix in PER_SLOT {
                out.push(Reading::unavailable(
                    format!("{base}.{suffix}"),
                    None,
                    "this slot is empty",
                ));
            }
            continue;
        }

        push_spec_opt(
            out,
            format!("{base}.capacity"),
            dimm.capacity_bytes.map(|b| serde_json::json!(b)),
            Some(Unit::Bytes),
            "no module size was read for this slot",
        );
        push_spec_opt(
            out,
            format!("{base}.speed"),
            dimm.speed_mts.map(|v| serde_json::json!(v)),
            Some(Unit::MegatransfersPerSecond),
            "SMBIOS reported no rated speed",
        );
        push_spec_opt(
            out,
            format!("{base}.configured_speed"),
            // `> 0` passed the substituted rated speed straight through, since
            // it was non-zero. The reader no longer substitutes, so the type
            // now carries the absence the guard could not see.
            dimm.configured_speed_mts.map(|v| serde_json::json!(v)),
            Some(Unit::MegatransfersPerSecond),
            "SMBIOS reported no configured speed",
        );
        push_spec_id(
            out,
            format!("{base}.type"),
            &format!("{:?}", dimm.memory_type).to_lowercase(),
        );
        push_spec_text(out, format!("{base}.manufacturer"), &dimm.manufacturer);
        push_spec_text(out, format!("{base}.part_number"), &dimm.part_number);
        push_spec_opt(
            out,
            format!("{base}.data_width"),
            dimm.data_width_bits
                .filter(|w| *w > 0)
                .map(|w| serde_json::json!(w)),
            Some(Unit::Count),
            "SMBIOS reported no data width",
        );
        push_spec_opt(
            out,
            format!("{base}.total_width"),
            dimm.total_width_bits
                .filter(|w| *w > 0)
                .map(|w| serde_json::json!(w)),
            Some(Unit::Count),
            "SMBIOS reported no total width",
        );
        // ECC is the widths differing, so it can only be stated when both are
        // known. Two zeros are equal, and would otherwise report "no ECC".
        //
        // That guard was right about the danger and wrong about the sentinel:
        // the readers defaulted `data_width` to **64** and `total_width` to
        // whatever `data_width` became, so both passed `> 0` and this published
        // `ecc: false` as `derived` for any DIMM whose widths were not read.
        // A `> 0` guard only defends against a zero; a plausible default walks
        // through it. The fields are `Option` now and the question is asked
        // directly.
        if let Some(ecc) = dimm.is_ecc() {
            out.push(Reading::derived(
                format!("{base}.ecc"),
                serde_json::json!(ecc),
                None,
            ));
        } else {
            out.push(Reading::unavailable(
                format!("{base}.ecc"),
                None,
                "ECC is inferred from the data and total widths, and one is unknown",
            ));
        }
        push_spec_opt(
            out,
            format!("{base}.voltage"),
            dimm.voltage.map(|v| serde_json::json!(v)),
            Some(Unit::Volts),
            "SMBIOS reported no operating voltage",
        );
    }
}

fn resolve_cpu_cache(out: &mut Vec<Reading>) {
    const TOTALS: [&str; 4] = [
        "cpu.cache.l1d",
        "cpu.cache.l1i",
        "cpu.cache.l2",
        "cpu.cache.l3",
    ];

    let monitor = match crate::cpu_cache::CpuCacheMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            for id in TOTALS {
                out.push(Reading::unavailable(
                    id,
                    Some(Unit::Bytes),
                    format!("cache topology unavailable: {e}"),
                ));
            }
            return;
        }
    };

    let topology = monitor.topology();
    // The platform sources state these in KiB. Converting here keeps every
    // capacity in the ontology in bytes, so an agent never has to ask which unit a
    // particular size field happens to use.
    let kib = |v: u64| (v > 0).then(|| serde_json::json!(v * 1024));
    for (id, value) in TOTALS.iter().zip([
        topology.total_l1d_kb,
        topology.total_l1i_kb,
        topology.total_l2_kb,
        topology.total_l3_kb,
    ]) {
        push_opt(
            out,
            *id,
            value.and_then(kib),
            Some(Unit::Bytes),
            "no total for this level: the platform did not list every cache at it \
             with a size (macOS publishes one representative size per level), or \
             lists none, or publishes a combined L1 rather than separate data and \
             instruction caches; the per-instance entities below carry the sizes",
        );
    }

    for (i, cache) in monitor.caches().iter().enumerate() {
        let base = format!("cpu.cache.{i}");
        push_id(
            out,
            format!("{base}.level"),
            &format!("{:?}", cache.level).to_lowercase(),
        );
        push_opt(
            out,
            format!("{base}.size"),
            cache.size_kb.and_then(kib),
            Some(Unit::Bytes),
            "the platform reported no size for this cache",
        );
        push_opt(
            out,
            format!("{base}.line_size"),
            cache.line_size.map(|b| serde_json::json!(b)),
            Some(Unit::Bytes),
            "the platform reported no line size for this cache",
        );
        push_opt(
            out,
            format!("{base}.shared_cpus"),
            (!cache.shared_cpu_list.trim().is_empty())
                .then(|| serde_json::json!(cache.shared_cpu_list)),
            Some(Unit::Text),
            "the platform does not publish which processors share this cache",
        );
    }
}

/// Reports `UnifiedMonitor::new` failing. The `gpu.<unreadable>` row is always
/// emitted. When every backend failed, `GpuCollection::auto_detect` hands back each
/// backend's reasons as data, so each one also gets its own
/// `gpu.backend.<vendor>.<unreadable>` row. Before, those rows only existed when
/// enumeration succeeded overall, so the failing vendors were named only in prose.
fn push_gpu_enumeration_failure(out: &mut Vec<Reading>, e: &crate::IronError) {
    if let crate::IronError::GpuDetectionFailed(failures) = e {
        push_backend_failures(out, failures);
    }
    out.push(Reading::unavailable(
        "gpu.<unreadable>",
        None,
        format!("GPU enumeration failed: {e}"),
    ));
}

/// One `gpu.backend.<vendor>.<unreadable>` row per backend that failed to build or
/// enumerate, carrying every error that backend reported. These are the backends
/// `GpuCollection::auto_detect` records and keeps going past, so the GPUs they
/// would have found are missing from the list rather than reported as absent.
fn push_backend_failures(out: &mut Vec<Reading>, failures: &[(&'static str, String)]) {
    let mut vendors: Vec<&'static str> = Vec::new();
    for (vendor, _) in failures {
        if !vendors.contains(vendor) {
            vendors.push(vendor);
        }
    }
    for vendor in vendors {
        let reasons: Vec<&str> = failures
            .iter()
            .filter(|(v, _)| *v == vendor)
            .map(|(_, e)| e.as_str())
            .collect();
        out.push(Reading::unavailable(
            format!("gpu.backend.{vendor}.<unreadable>"),
            None,
            format!(
                "the {vendor} GPU backend could not read its adapters, so any {vendor} GPU is not counted: {}",
                reasons.join("; ")
            ),
        ));
    }
}

fn resolve_gpu(out: &mut Vec<Reading>) {
    // A failed enumeration reports against `gpu.<unreadable>`, not `gpu.<none>`.
    // `gpu.<none>` means the GPU domain enumerated nothing, which is a claim
    // about the machine. A failure to enumerate says nothing about whether GPUs
    // exist, so it has its own diagnostic and carries the error text.
    //
    // Before that, the failure was reported against `gpu.<none>`, which told an
    // agent the machine has no GPU when the reader simply could not look.
    //
    // Reporting it as an unavailable `gpu.0.name` asserted that adapter zero
    // exists and could not be read, when the truth is that no adapter is known
    // to exist at all. It also broke the schema's own promise: `gpu.{n}.name` is
    // declared non-nullable, meaning a GPU always has a name, so an unavailable
    // one is by definition a reader bug. On a headless CI runner that is exactly
    // what it was, and `non_nullable_entities_are_never_null` said so — on Linux,
    // where there is no GPU. Every machine that had one passed.
    let monitor = match crate::UnifiedMonitor::new() {
        Ok(monitor) => monitor,
        Err(e) => {
            push_gpu_enumeration_failure(out, &e);
            return;
        }
    };
    // Per adapter, not all-or-nothing. This took `snapshot_gpus()`, which fails
    // as a whole when any one adapter's query fails, and answered that with
    // `gpu.<none>` -- the row declared to mean "this domain enumerated nothing".
    // A machine with two GPUs and one flaky driver was reported as having no
    // GPU, and the adapter that read fine was dropped with it. The partial
    // snapshot is index-aligned, so a failure keeps its adapter's number.
    // A backend whose detection failed is reported by name, whether or not another
    // backend found GPUs. Before this, its cards were simply absent from the list,
    // and a machine with one failed backend read the same as one with no GPU there.
    let failures = monitor.gpus().detection_failures();
    push_backend_failures(out, failures);
    let gpus = monitor.gpus().snapshot_all_partial();
    if gpus.is_empty() {
        // Absent hardware is a fact, not a failure, and not a zero-valued GPU. But
        // with a backend that failed, the empty list says nothing about this
        // machine: `gpu.<none>` is only true when every backend reported.
        if failures.is_empty() {
            out.push(Reading::unavailable(
                "gpu.<none>",
                None,
                "no GPU detected on this machine",
            ));
        }
        return;
    }

    // Six of these entities used to name the driver or the vendor as the party
    // that reported nothing -- "driver reports no power telemetry", "vendor
    // publishes no thermal limit for this adapter". On this machine's AMD
    // integrated GPU all six were false in the same way: the Windows AMD
    // backend sets `clocks` and `power` to `None` without consulting anything,
    // and the Intel one says so in a comment ("nothing is read on this
    // platform, so nothing is reported"). AMD's ADL libraries are installed
    // here -- `atiadlxx.dll` and `amdadlx64.dll` are both in System32 -- so the
    // driver does publish this and IronMonitor has no binding to ask it.
    //
    // The reasons now say what was read rather than what a vendor supposedly
    // withholds. They stay true for an NVIDIA card, where NVML *was* asked and
    // declined.
    const NO_ADAPTER_TEMPERATURE: &str = concat!(
        "no temperature was read for this adapter. NVML answers for NVIDIA ",
        "cards; on Windows an AMD or Intel adapter has no source in ironmon but ",
        "an OpenHardwareMonitor or LibreHardwareMonitor WMI namespace, which ",
        "exists only where one of those tools is installed. An adapter with no ",
        "sensor and a ironmon with no binding to the vendor SDK are ",
        "indistinguishable from here"
    );
    const NO_ADAPTER_THERMAL_LIMIT: &str = concat!(
        "no thermal limit was read for this adapter. NVML publishes one for ",
        "NVIDIA cards; the Windows AMD and Intel backends fill this field with ",
        "nothing, without asking the driver whether it has one"
    );
    const NO_ADAPTER_SHUTDOWN_THRESHOLD: &str = concat!(
        "no shutdown threshold was read for this adapter. NVML publishes one ",
        "for NVIDIA cards; the Windows AMD and Intel backends fill this field ",
        "with nothing, without asking the driver whether it has one"
    );
    const NO_ADAPTER_POWER_DRAW: &str = concat!(
        "no power draw was read for this adapter. NVML reports it for NVIDIA ",
        "cards; the Windows AMD and Intel backends set this field to nothing ",
        "without consulting the driver, and both vendors expose it through a ",
        "library IronMonitor does not bind"
    );
    const NO_ADAPTER_POWER_CAP: &str = concat!(
        "no enforced power cap was read for this adapter. See the power draw ",
        "beside it: on Windows the AMD and Intel backends consult nothing for ",
        "either figure"
    );
    const NO_ADAPTER_CLOCK: &str = concat!(
        "no graphics clock was read for this adapter. NVML reports it for ",
        "NVIDIA cards, the Linux sysfs readers report it for AMD and Intel, ",
        "and the Windows AMD and Intel backends consult nothing -- there is no ",
        "clock in the Windows GPU performance counters, and the vendor ",
        "libraries that do carry one are not bound"
    );
    const NO_ADAPTER_CLOCK_CEILING: &str = concat!(
        "no graphics clock ceiling was read for this adapter. See the clock ",
        "beside it"
    );

    const NO_ADAPTER_UTILIZATION: &str = concat!(
        "no utilization counter was read for this adapter; the backend that ",
        "queried it reports none, which is not the same as an idle engine"
    );

    for (i, gpu) in gpus.iter().enumerate() {
        let gpu = match gpu {
            Ok(gpu) => gpu,
            Err(e) => {
                if let Some(info) = monitor
                    .gpus()
                    .gpus()
                    .get(i)
                    .and_then(|device| device.static_info().ok())
                {
                    push_text(out, format!("gpu.{i}.name"), &info.name);
                    push_id(
                        out,
                        format!("gpu.{i}.vendor"),
                        &format!("{:?}", info.vendor).to_lowercase(),
                    );
                }
                out.push(Reading::unavailable(
                    format!("gpu.{i}.<unreadable>"),
                    None,
                    format!("this adapter was enumerated but its query failed: {e}"),
                ));
                continue;
            }
        };
        let base = format!("gpu.{i}");
        push_text(out, format!("{base}.name"), &gpu.static_info.name);
        out.push(Reading::measured(
            format!("{base}.vendor"),
            serde_json::json!(format!("{:?}", gpu.static_info.vendor).to_lowercase()),
            Some(Unit::Identifier),
        ));

        let dynamic = &gpu.dynamic_info;
        // This comment used to say utilization was not an Option, because the
        // collection layer flattened an absent counter to zero. The field became
        // `Option<u8>` and this call stayed `Reading::measured`, so an adapter
        // with no counter was published as a *measured* reading whose value was
        // null -- neither a number nor an absence with a reason.
        push_opt(
            out,
            format!("{base}.utilization"),
            dynamic.utilization.map(|u| serde_json::json!(u)),
            Some(Unit::Percent),
            NO_ADAPTER_UTILIZATION,
        );
        push_opt(
            out,
            format!("{base}.thermal.temperature"),
            dynamic.thermal.temperature.map(|t| serde_json::json!(t)),
            Some(Unit::Celsius),
            NO_ADAPTER_TEMPERATURE,
        );
        push_opt(
            out,
            format!("{base}.thermal.max_temperature"),
            dynamic
                .thermal
                .max_temperature
                .map(|t| serde_json::json!(t)),
            Some(Unit::Celsius),
            NO_ADAPTER_THERMAL_LIMIT,
        );
        push_opt(
            out,
            format!("{base}.thermal.critical_temperature"),
            dynamic
                .thermal
                .critical_temperature
                .map(|t| serde_json::json!(t)),
            Some(Unit::Celsius),
            NO_ADAPTER_SHUTDOWN_THRESHOLD,
        );
        push_opt(
            out,
            format!("{base}.power.draw"),
            dynamic.power.draw.map(|p| serde_json::json!(p)),
            Some(Unit::Milliwatts),
            NO_ADAPTER_POWER_DRAW,
        );
        push_opt(
            out,
            format!("{base}.power.limit"),
            dynamic.power.limit.map(|p| serde_json::json!(p)),
            Some(Unit::Milliwatts),
            NO_ADAPTER_POWER_CAP,
        );
        push_opt(
            out,
            format!("{base}.clocks.graphics"),
            dynamic.clocks.graphics.map(|c| serde_json::json!(c)),
            Some(Unit::Megahertz),
            NO_ADAPTER_CLOCK,
        );
        push_opt(
            out,
            format!("{base}.clocks.graphics.max"),
            dynamic.clocks.graphics_max.map(|c| serde_json::json!(c)),
            Some(Unit::Megahertz),
            NO_ADAPTER_CLOCK_CEILING,
        );

        // Each figure stands on its own now. The old gate was `total > 0`,
        // which published *both* as unavailable whenever the total was missing
        // -- including the case where the used bytes were read perfectly well
        // and only the adapter's capacity was unknown, which is what the WMI
        // readers hit. It also had to infer absence from a zero, because the
        // zero was all the type could carry.
        let mem = &dynamic.memory;
        for (suffix, value) in [("total", mem.total), ("used", mem.used)] {
            match value {
                Some(bytes) => out.push(Reading::measured(
                    format!("{base}.memory.{suffix}"),
                    serde_json::json!(bytes),
                    Some(Unit::Bytes),
                )),
                None => out.push(Reading::unavailable(
                    format!("{base}.memory.{suffix}"),
                    Some(Unit::Bytes),
                    "the driver reported no figure for it. Unified-memory parts \
                     have no discrete video memory to report, and some adapters \
                     publish usage without publishing a capacity",
                )),
            }
        }
    }

    // Publish the adapters' identifiers for the inference matcher to read out of band, so
    // it need not pull these readers into its own pass. Same enumeration, same indices.
    publish_gpu_identity(gpu_identities(&gpus, &monitor));
}

// ── Helpers ──────────────────────────────────────────────────────────────────

/// Make a device name safe to use as one segment of a dotted id.
///
/// Device names are chosen by vendors and drivers, not by ironmon: Windows hands back
/// "Bluetooth Network Connection", and VLAN interfaces carry dots. Both break the id
/// contract — a dot creates a spurious path segment, and whitespace makes the id
/// impossible to pass to `ironmon get` without quoting. Substitution is lossy but
/// total, which matters more here than being reversible: an id an agent cannot type
/// is not an id.
pub(crate) fn id_segment(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    // Collapse runs so "Bluetooth Network Connection" does not become a thicket of
    // underscores, and trim the edges.
    let mut out = String::with_capacity(cleaned.len());
    let mut last_underscore = false;
    for c in cleaned.chars() {
        if c == '_' {
            if !last_underscore {
                out.push(c);
            }
            last_underscore = true;
        } else {
            out.push(c);
            last_underscore = false;
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        "unnamed".to_string()
    } else {
        trimmed
    }
}

/// Strings that name an absence rather than state a value.
///
/// DMI is the reason this exists: firmware tables routinely carry "n/a" or
/// "unknown" where a board vendor left a field unfilled, and passing those
/// through as `measured` hands an agent a reading that says nothing while
/// looking exactly like one that says something. `board.firmware.{n}.version`
/// did that on Linux CI runners, whose virtualised firmware fills two entries
/// with "n/a".
///
/// The list matches `unknown_is_never_dressed_as_a_measurement` in
/// `tests/ontology_conformance.rs`, which forbids these values in readings. It
/// is enforced here, at the one place every text reading passes through, rather
/// than in each reader — the conformance test has caught this class three times
/// now, always in a different reader.
const ABSENCE_WORDS: [&str; 5] = ["unknown", "unspecified", "undetermined", "n/a", "none"];

/// Public because the agent tool surface needs the *same* predicate, not a
/// second copy of the list. `ai_api::call_tool` applies it to every value it
/// returns; before that it had no guard at all, and `get_usb_devices` handed an
/// agent `"speed": "Unknown"` seventy times on one machine while the ontology
/// was rejecting that exact string.
pub fn names_an_absence(value: &str) -> bool {
    let v = value.trim().to_ascii_lowercase();
    ABSENCE_WORDS.contains(&v.as_str())
}

pub(super) fn push_text(out: &mut Vec<Reading>, id: impl Into<String>, value: &str) {
    push_str_as(out, id, value, Unit::Text, Provenance::Measured);
}

/// `push_text` for a firmware-declared string. The absence handling is
/// identical; only the provenance differs, and it differs because a DIMM's
/// manufacturer was not measured off the module -- the SMBIOS table said so.
pub(super) fn push_spec_text(out: &mut Vec<Reading>, id: impl Into<String>, value: &str) {
    push_str_as(out, id, value, Unit::Text, Provenance::Specification);
}

pub(super) fn push_id(out: &mut Vec<Reading>, id: impl Into<String>, value: &str) {
    push_str_as(out, id, value, Unit::Identifier, Provenance::Measured);
}

/// `push_id` for a firmware-declared identifier.
pub(super) fn push_spec_id(out: &mut Vec<Reading>, id: impl Into<String>, value: &str) {
    push_str_as(out, id, value, Unit::Identifier, Provenance::Specification);
}

/// The one place a string reading becomes a `Reading`.
///
/// Both guards below were added after the fact, each because a reader had
/// already tripped it. An empty string is an absence, and a string that spells
/// an absence -- an enum's `Unknown` variant lowercased, most often -- is also
/// an absence however confidently it arrives. Keeping this in one function is
/// why the second guard only had to be written once: the conformance test has
/// caught this class three times, in three different readers.
pub(super) fn push_str_as(
    out: &mut Vec<Reading>,
    id: impl Into<String>,
    value: &str,
    unit: Unit,
    provenance: Provenance,
) {
    let id = id.into();
    if value.trim().is_empty() {
        out.push(Reading::unavailable(
            id,
            Some(unit),
            "reader returned an empty string",
        ));
        return;
    }
    if names_an_absence(value) {
        out.push(Reading::unavailable(
            id,
            Some(unit),
            format!(
                "reader returned {:?}, which names an absence rather than a value",
                value.trim()
            ),
        ));
        return;
    }
    let json = serde_json::json!(value);
    out.push(match provenance {
        Provenance::Specification => Reading::spec(id, json, Some(unit)),
        Provenance::Derived => Reading::derived(id, json, Some(unit)),
        _ => Reading::measured(id, json, Some(unit)),
    });
}

pub(super) fn push_opt(
    out: &mut Vec<Reading>,
    id: impl Into<String>,
    value: Option<serde_json::Value>,
    unit: Option<Unit>,
    why_absent: &str,
) {
    match value {
        // A string that names an absence is an absence, however it arrived.
        // `push_text` and `push_id` were guarded first on the reasoning that
        // they were the only route a text reading could take; they were not.
        // `pci.*.link.speed` came through here as "unknown" with measured
        // provenance, on Linux, where PCIe link training is readable and some
        // devices report exactly that word.
        Some(v) if v.as_str().is_some_and(names_an_absence) => {
            out.push(Reading::unavailable(
                id,
                unit,
                format!(
                    "reader returned {}, which names an absence rather than a value",
                    v
                ),
            ));
        }
        Some(v) => out.push(Reading::measured(id, v, unit)),
        None => out.push(Reading::unavailable(id, unit, why_absent)),
    }
}

/// The platform CPU reader, keeping the error text.
///
/// `.ok()` threw it away, so every failure surfaced as the same sentence — "the
/// platform CPU reader returned an error" — with no way to tell a permission
/// problem from a parse failure from an unimplemented platform. There is a test
/// called `every_absence_carries_a_usable_reason`; a constant string satisfies
/// it and tells a reader nothing.
fn read_cpu_stats() -> Result<crate::core::cpu::CpuStats, String> {
    #[cfg(windows)]
    {
        crate::platform::windows::read_cpu_stats().map_err(|e| e.to_string())
    }
    #[cfg(target_os = "linux")]
    {
        crate::platform::linux::read_cpu_stats().map_err(|e| e.to_string())
    }
    #[cfg(target_os = "macos")]
    {
        crate::platform::macos::read_cpu_stats().map_err(|e| e.to_string())
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        Err("no CPU reader is implemented for this platform".to_string())
    }
}

/// The platform memory reader, keeping the error text. See [`read_cpu_stats`].
fn read_memory_stats() -> Result<crate::core::memory::MemoryStats, String> {
    #[cfg(windows)]
    {
        crate::platform::windows::read_memory_stats().map_err(|e| e.to_string())
    }
    #[cfg(target_os = "linux")]
    {
        crate::platform::linux::read_memory_stats().map_err(|e| e.to_string())
    }
    #[cfg(target_os = "macos")]
    {
        crate::platform::macos::read_memory_stats().map_err(|e| e.to_string())
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        Err("no memory reader is implemented for this platform".to_string())
    }
}

fn detect_board() -> Option<crate::core::platform_info::BoardInfo> {
    #[cfg(windows)]
    {
        crate::platform::windows::detect_platform().ok()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Check a snapshot against the ontology's declared ranges.
///
/// Returns one message per reading that is physically impossible. An empty result
/// is the assertion this repository's plausibility tier makes, available to any
/// consumer rather than only to the test suite.
pub fn validate(readings: &[Reading]) -> Vec<String> {
    let ontology = ontology();
    let mut problems = Vec::new();
    for r in readings {
        let Some(value) = r.value.as_ref().and_then(|v| v.as_f64()) else {
            continue;
        };
        if let Some(entity) = lookup_template(ontology, &r.id) {
            if let Some(problem) = entity.validate_range(value) {
                problems.push(problem);
            }
        }
    }
    problems
}

/// The sentinel an identifier value becomes when withheld. It is deliberately not a
/// plausible serial: a consumer that ignores the note still cannot mistake it for a
/// real reading.
pub const REDACTED_IDENTIFIER: &str = "[redacted:identifier]";

/// Withhold the value of every reading the ontology declares `identifying`,
/// replacing it with [`REDACTED_IDENTIFIER`] and a note that says why and how to
/// include it. Returns the number of readings redacted.
///
/// This is presentation, not resolution: the resolver still read the real value and
/// `validate` still saw it. Provenance is left untouched — the value *was* measured;
/// it is simply not shown — so a withheld identifier stays distinct from an
/// `unavailable` one that could not be read at all. The classification is the
/// entity's own `is_identifier()`, the same set `describe` publishes, so a tool that
/// redacts from the schema and this command redact exactly the same fields.
pub fn redact_identifiers(readings: &mut [Reading]) -> usize {
    let ontology = ontology();
    let mut redacted = 0;
    for r in readings.iter_mut() {
        if r.value.is_none() {
            continue;
        }
        if lookup_template(ontology, &r.id).is_some_and(Entity::is_identifier) {
            r.value = Some(serde_json::json!(REDACTED_IDENTIFIER));
            r.note = Some(
                "identifier withheld by --redact-identifiers; omit the flag to show".to_string(),
            );
            redacted += 1;
        }
    }
    redacted
}

// ── Agents ───────────────────────────────────────────────────────────────────

/// Whether the scan supports saying there are no recordings. A scan cut short by its
/// deadline does not, even when it read nothing: the files it never reached may be
/// recordings, and `agents.recordings.<truncated>` reports them.
fn claims_no_recordings(scan: &crate::agents::Scan) -> bool {
    scan.is_complete() && scan.recordings() == 0
}

/// Agent recordings: what IronObserver wrote, read from disk, metadata only.
///
/// A one-shot read never runs an import and never calls a remote. It reads the scan
/// cache and the recordings directory within the query deadline, and checks whether
/// `ironobs` is on PATH without running it. When the deadline stops the read short,
/// every count that depends on the files not read is reported unavailable. The
/// engine request figures come from the Inference poller, which a one-shot read does
/// not run, so they are reported absent with that reason.
fn resolve_agents(out: &mut Vec<Reading>) {
    use crate::agents::ironobs::{self, Cycle};
    use crate::agents::report::{cycle_text, none_reason};
    use crate::agents::KNOWN_PRODUCERS;
    use crate::agents::{REMOTE_COST_POINTER, REMOTE_NOT_READ};
    use serde_json::json;

    let st = ironobs::AgentsState::query();
    let scan = st.scan_or_empty();
    let dir = st.recordings_dir.display().to_string();
    push_text(out, "agents.recordings.dir", &dir);

    let reason = none_reason(&scan);
    let recordings = scan.recordings();
    // Counts are reported only when every recording file was read. A partial sum
    // would look like a reading, and is not one.
    let whole = scan.is_complete() && recordings > 0;
    let counted = |n: usize| whole.then(|| json!(n));

    if claims_no_recordings(&scan) {
        out.push(Reading::unavailable(
            "agents.recordings.<none>",
            None,
            reason.clone(),
        ));
    }
    push_opt(
        out,
        "agents.recordings.files",
        scan.dir_exists.then(|| json!(scan.files)),
        Some(Unit::Count),
        "the recordings directory does not exist",
    );
    push_opt(
        out,
        "agents.recordings.rejected",
        scan.dir_exists
            .then(|| json!(scan.refused_count() + scan.corrupt_files)),
        Some(Unit::Count),
        "the recordings directory does not exist",
    );
    if scan.files_truncated > 0 {
        out.push(Reading::unavailable(
            "agents.recordings.<truncated>",
            None,
            format!(
                "read {} of {} recording file(s) within the read bound; {} were not read",
                scan.files,
                scan.files + scan.files_truncated,
                scan.files_truncated
            ),
        ));
    }

    match &st.ironobs {
        Some(bin) if bin.probed => push_opt(
            out,
            "agents.ironobs.version",
            bin.version.clone().map(|v| json!(v)),
            Some(Unit::Text),
            "ironobs is installed but printed no usable version",
        ),
        Some(_) => out.push(Reading::unavailable(
            "agents.ironobs.version",
            Some(Unit::Text),
            "ironobs is installed; the background reader probes it, and a one-shot read does not",
        )),
        None => {
            out.push(Reading::unavailable(
                "agents.ironobs.<none>",
                None,
                ironobs::NOT_INSTALLED,
            ));
            out.push(Reading::unavailable(
                "agents.ironobs.version",
                Some(Unit::Text),
                "ironobs is not on PATH",
            ));
        }
    }

    match &st.cycle {
        Cycle::Blocked(why) => out.push(Reading::unavailable(
            "agents.import.state",
            Some(Unit::Text),
            why.clone(),
        )),
        _ => push_text(
            out,
            "agents.import.state",
            &cycle_text(&st, chrono::Utc::now()),
        ),
    }
    for imp in &st.imports {
        let id = format!("agents.import.{}.state", imp.importer.key());
        if !imp.source_exists {
            out.push(Reading::unavailable(
                id,
                Some(Unit::Text),
                format!(
                    "not run: no `{}` folder to import",
                    imp.importer.source_folder()
                ),
            ));
            continue;
        }
        let last = match &imp.last {
            Some(l) => format!("last import at {}: {}", l.at.to_rfc3339(), l.text),
            None => "no import has finished".to_string(),
        };
        let selection = match (imp.watermark, imp.first_since) {
            (Some(w), _) => format!(
                "sessions modified since {} are selected; sessions not written in the 7 days before the first import are not imported",
                w.to_rfc3339()
            ),
            (None, Some(t)) => format!(
                "sessions not written in the 7 days before the first import (from {}) are not imported",
                t.to_rfc3339()
            ),
            (None, None) => "the first import selects sessions written in the 7 days before it runs; older sessions are not imported".to_string(),
        };
        push_text(out, id, &format!("{last}; {selection}"));
    }
    push_opt(
        out,
        "agents.import.last_written",
        scan.newest_written.map(|t| json!(t.to_rfc3339())),
        Some(Unit::Text),
        if scan.is_complete() {
            "no recording file has been written yet"
        } else {
            "the read stopped before any recording file's time was read"
        },
    );

    push_opt(
        out,
        "agents.sessions.count",
        counted(scan.sessions_count()),
        Some(Unit::Count),
        reason.as_str(),
    );
    push_opt(
        out,
        "agents.sessions.active",
        counted(scan.active_count()),
        Some(Unit::Count),
        reason.as_str(),
    );
    push_opt(
        out,
        "agents.sessions.in_progress_unevidenced",
        counted(scan.unevidenced_count()),
        Some(Unit::Count),
        reason.as_str(),
    );
    push_opt(
        out,
        "agents.sessions.subagents",
        counted(scan.subagent_count()),
        Some(Unit::Count),
        reason.as_str(),
    );
    push_opt(
        out,
        "agents.workflows.count",
        counted(scan.workflow_count()),
        Some(Unit::Count),
        reason.as_str(),
    );
    let tokens_why = if whole {
        "no recording reports token usage"
    } else {
        reason.as_str()
    };
    push_opt(
        out,
        "agents.sessions.input_tokens",
        whole
            .then(|| scan.input_tokens().map(|v| json!(v)))
            .flatten(),
        Some(Unit::Count),
        tokens_why,
    );
    push_opt(
        out,
        "agents.sessions.output_tokens",
        whole
            .then(|| scan.output_tokens().map(|v| json!(v)))
            .flatten(),
        Some(Unit::Count),
        tokens_why,
    );

    for p in KNOWN_PRODUCERS {
        let id = format!("agents.producer.{}.sessions", p.key);
        if let Some(why) = p.not_read {
            out.push(Reading::unavailable(id, Some(Unit::Count), why));
            continue;
        }
        let n = scan.producer_count(p.key);
        let why = if whole {
            format!("no {} recordings were read", p.label)
        } else {
            reason.clone()
        };
        push_opt(
            out,
            id,
            counted(n).filter(|_| n > 0),
            Some(Unit::Count),
            &why,
        );
    }
    if whole {
        for key in scan.producers() {
            if KNOWN_PRODUCERS.iter().any(|p| p.key == key) {
                continue;
            }
            let n = scan.producer_count(&key);
            out.push(Reading::measured(
                format!("agents.producer.{key}.sessions"),
                json!(n),
                Some(Unit::Count),
            ));
        }
    }

    out.push(Reading::unavailable(
        "agents.remote.<none>",
        None,
        format!("not read: {REMOTE_NOT_READ}; {REMOTE_COST_POINTER}"),
    ));

    let not_polled = "the engine's request figures come from the Inference tab's poller, which a one-shot read does not run";
    out.push(Reading::unavailable(
        "agents.engine.requests.active",
        Some(Unit::Count),
        not_polled,
    ));
    out.push(Reading::unavailable(
        "agents.engine.requests.recent",
        Some(Unit::Count),
        not_polled,
    ));
}

// ── Inference ────────────────────────────────────────────────────────────────

/// Timeout for the snapshot's one request to an engine. A refused connection is
/// immediate, so this only bounds a host that accepts the connection and goes quiet.
const INFERENCE_SNAPSHOT_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(300);

const COUNTER_ABSENT: &str = "the engine does not report this counter";
const FIGURE_ABSENT: &str = "the engine does not report this figure";
const RATE_NEEDS_TWO: &str = "a rate needs two samples; this query took one";
const RATIO_NEEDS_TWO: &str =
    "a hit ratio is taken over the window between two samples; this query took one";

/// Inference engines: IronWorks, and the local providers read once each.
/// Remote providers are never read here; see `resolve_remote_inference`.
fn resolve_inference(out: &mut Vec<Reading>) {
    resolve_ironworks(out, &crate::inference::ironworks::endpoint_from_env());
    resolve_local_inference(out);
    resolve_remote_inference(out);
}

/// Remote providers are read only by the background poller of the TUI and GUI,
/// never here: a snapshot or a get must not start a request to a hosted API, nor
/// spend a usage quota. Each remote value is therefore reported unavailable, with
/// the reason, so an agent knows where to look.
fn resolve_remote_inference(out: &mut Vec<Reading>) {
    use crate::inference::ProviderKind;
    const WHERE: &str = "read only by the background poller of the TUI and GUI, once configured; snapshot and get do not request remote providers";
    for kind in [ProviderKind::OpenAi, ProviderKind::Anthropic] {
        let p = kind.as_str();
        out.push(Reading::unavailable(
            format!("inference.{p}.<none>"),
            None,
            WHERE,
        ));
        out.push(Reading::unavailable(
            format!("inference.{p}.models_listed"),
            Some(Unit::Count),
            WHERE,
        ));
        out.push(Reading::unavailable(
            format!("inference.{p}.cost.currency"),
            Some(Unit::Text),
            WHERE,
        ));
        out.push(Reading::unavailable(
            format!("inference.{p}.cost.period_start"),
            Some(Unit::Text),
            WHERE,
        ));
        out.push(Reading::unavailable(
            format!("inference.{p}.cost.period_end"),
            Some(Unit::Text),
            WHERE,
        ));
    }
    out.push(Reading::unavailable(
        "inference.openai.cost.month_to_date",
        Some(Unit::Amount),
        WHERE,
    ));
    out.push(Reading::unavailable(
        "inference.anthropic.cost.month_to_date_cents",
        Some(Unit::Amount),
        WHERE,
    ));
}

/// Each local provider is read once, on its own thread, under the IronWorks
/// snapshot deadline, so one that drops its packets cannot hold up the others.
/// A single sample gives no rate, so rates and ratios are reported unavailable.
fn resolve_local_inference(out: &mut Vec<Reading>) {
    use crate::inference::local::{all_from_env, reason};
    use crate::inference::{ProviderKind, ProviderSample, SourceError};

    let sources = all_from_env();
    let results: Vec<(ProviderKind, String, Result<ProviderSample, SourceError>)> =
        std::thread::scope(|scope| {
            let handles: Vec<_> = sources
                .iter()
                .map(|source| {
                    scope.spawn(move || {
                        let read = source.poll(INFERENCE_SNAPSHOT_TIMEOUT);
                        (source.kind(), source.endpoint(), read)
                    })
                })
                .collect();
            handles
                .into_iter()
                .filter_map(|handle| handle.join().ok())
                .collect()
        });
    for (kind, endpoint, read) in results {
        match read {
            Ok(sample) => push_local_sample(out, kind, &sample),
            Err(error) => out.push(Reading::unavailable(
                format!("inference.{}.<none>", kind.as_str()),
                None,
                reason(kind, &endpoint, &error),
            )),
        }
    }
}

/// A mean since the engine started: a seconds total over its count, from one sample.
/// Unavailable when either is unreported or nothing has been counted yet.
fn push_mean(
    out: &mut Vec<Reading>,
    id: &str,
    sample: &crate::inference::ProviderSample,
    seconds: &str,
    count: &str,
) {
    let reading = match (sample.seconds.get(seconds), sample.counters.get(count)) {
        (Some(total), Some(&n)) if n > 0 => Reading {
            id: id.to_string(),
            value: Some(serde_json::json!(total / n as f64)),
            provenance: Provenance::Derived,
            unit: Some(Unit::Seconds),
            note: None,
        },
        (Some(_), Some(_)) => Reading::unavailable(
            id,
            Some(Unit::Seconds),
            "nothing has been counted since the engine started",
        ),
        _ => Reading::unavailable(
            id,
            Some(Unit::Seconds),
            "the server does not report this value",
        ),
    };
    out.push(reading);
}

/// The engine's GPU energy counter, read now from NVML for the GPUs it is known to use.
fn push_energy(
    out: &mut Vec<Reading>,
    kind: crate::inference::ProviderKind,
    sample: &crate::inference::ProviderSample,
) {
    let id = format!("inference.{}.energy.gpu_millijoules_total", kind.as_str());
    out.push(match crate::inference::energy::read_for(kind, sample) {
        Ok(energy) => Reading::measured(
            id,
            serde_json::json!(energy.millijoules),
            Some(Unit::Millijoules),
        ),
        Err(reason) => Reading::unavailable(id, Some(Unit::Millijoules), reason),
    });
}

/// The readings one local provider's sample supports. Only ids declared for that
/// provider are emitted, and a value the server did not report is unavailable.
fn push_local_sample(
    out: &mut Vec<Reading>,
    kind: crate::inference::ProviderKind,
    sample: &crate::inference::ProviderSample,
) {
    use crate::inference::ProviderKind as K;
    use serde_json::json;

    let counter = |name: &str| sample.counters.get(name).map(|v| json!(v));
    let seconds = |name: &str| sample.seconds.get(name).map(|v| json!(v));
    let gauge_count = |name: &str| sample.gauges.get(name).map(|v| json!(*v as u64));
    let text = |v: &Option<String>| v.as_ref().map(|s| json!(s));
    const NOT_REPORTED: &str = "the server does not report this value";
    const NOTHING_LOADED: &str = "the server reports no model loaded";

    match kind {
        K::Ollama => {
            push_opt(
                out,
                "inference.ollama.version",
                text(&sample.identity.version),
                Some(Unit::Text),
                NOT_REPORTED,
            );
            push_opt(
                out,
                "inference.ollama.model",
                text(&sample.identity.model),
                Some(Unit::Text),
                NOTHING_LOADED,
            );
            push_opt(
                out,
                "inference.ollama.models_loaded",
                gauge_count("models_loaded"),
                Some(Unit::Count),
                NOT_REPORTED,
            );
        }
        K::LmStudio => {
            push_opt(
                out,
                "inference.lmstudio.model",
                text(&sample.identity.model),
                Some(Unit::Text),
                NOTHING_LOADED,
            );
            push_opt(
                out,
                "inference.lmstudio.models_loaded",
                gauge_count("models_loaded"),
                Some(Unit::Count),
                NOT_REPORTED,
            );
        }
        K::MlxLm => {
            push_opt(
                out,
                "inference.mlx.health",
                text(&sample.identity.status),
                Some(Unit::Text),
                NOT_REPORTED,
            );
        }
        K::LlamaCpp => {
            push_opt(
                out,
                "inference.llamacpp.prompt_tokens_total",
                counter("prompt_tokens_total"),
                Some(Unit::Count),
                NOT_REPORTED,
            );
            push_opt(
                out,
                "inference.llamacpp.predicted_tokens_total",
                counter("tokens_predicted_total"),
                Some(Unit::Count),
                NOT_REPORTED,
            );
            push_opt(
                out,
                "inference.llamacpp.decodes_total",
                counter("n_decode_total"),
                Some(Unit::Count),
                NOT_REPORTED,
            );
            push_opt(
                out,
                "inference.llamacpp.requests_processing",
                gauge_count("requests_processing"),
                Some(Unit::Count),
                NOT_REPORTED,
            );
            push_opt(
                out,
                "inference.llamacpp.requests_deferred",
                gauge_count("requests_deferred"),
                Some(Unit::Count),
                NOT_REPORTED,
            );
            for (id, name) in [
                (
                    "inference.llamacpp.prompt_seconds_total",
                    "prompt_seconds_total",
                ),
                (
                    "inference.llamacpp.predicted_seconds_total",
                    "tokens_predicted_seconds_total",
                ),
            ] {
                push_opt(out, id, seconds(name), Some(Unit::Seconds), NOT_REPORTED);
            }
            push_mean(
                out,
                "inference.llamacpp.prefill.seconds_per_token_since_start",
                sample,
                "prompt_seconds_total",
                "prompt_tokens_total",
            );
            push_mean(
                out,
                "inference.llamacpp.decode.seconds_per_token_since_start",
                sample,
                "tokens_predicted_seconds_total",
                "tokens_predicted_total",
            );
            push_energy(out, kind, sample);
            out.push(Reading::unavailable(
                "inference.llamacpp.prompt_tok_s",
                Some(Unit::TokensPerSecond),
                RATE_NEEDS_TWO,
            ));
            out.push(Reading::unavailable(
                "inference.llamacpp.predicted_tok_s",
                Some(Unit::TokensPerSecond),
                RATE_NEEDS_TWO,
            ));
        }
        K::Vllm => {
            push_opt(
                out,
                "inference.vllm.model",
                text(&sample.identity.model),
                Some(Unit::Text),
                NOT_REPORTED,
            );
            push_opt(
                out,
                "inference.vllm.generation_tokens_total",
                counter("generation_tokens_total"),
                Some(Unit::Count),
                NOT_REPORTED,
            );
            push_opt(
                out,
                "inference.vllm.prompt_tokens_total",
                counter("prompt_tokens_total"),
                Some(Unit::Count),
                NOT_REPORTED,
            );
            push_opt(
                out,
                "inference.vllm.request_success_total",
                counter("request_success_total"),
                Some(Unit::Count),
                NOT_REPORTED,
            );
            push_opt(
                out,
                "inference.vllm.num_preemptions_total",
                counter("num_preemptions_total"),
                Some(Unit::Count),
                NOT_REPORTED,
            );
            push_opt(
                out,
                "inference.vllm.prefix_cache_hits_total",
                counter("prefix_cache_hits_total"),
                Some(Unit::Count),
                NOT_REPORTED,
            );
            push_opt(
                out,
                "inference.vllm.prefix_cache_queries_total",
                counter("prefix_cache_queries_total"),
                Some(Unit::Count),
                NOT_REPORTED,
            );
            push_opt(
                out,
                "inference.vllm.requests_running",
                gauge_count("num_requests_running"),
                Some(Unit::Count),
                NOT_REPORTED,
            );
            push_opt(
                out,
                "inference.vllm.requests_waiting",
                gauge_count("num_requests_waiting"),
                Some(Unit::Count),
                NOT_REPORTED,
            );
            for key in ["ttft", "queue", "prefill", "decode", "inter_token", "e2e"] {
                let metric = match key {
                    "ttft" => "time_to_first_token_seconds",
                    "queue" => "request_queue_time_seconds",
                    "prefill" => "request_prefill_time_seconds",
                    "decode" => "request_decode_time_seconds",
                    "inter_token" => "inter_token_latency_seconds",
                    _ => "e2e_request_latency_seconds",
                };
                let (sum, count) = (format!("{metric}_sum"), format!("{metric}_count"));
                let base = format!("inference.vllm.latency.{key}");
                push_opt(
                    out,
                    format!("{base}.seconds_total"),
                    seconds(&sum),
                    Some(Unit::Seconds),
                    NOT_REPORTED,
                );
                push_opt(
                    out,
                    format!("{base}.count"),
                    counter(&count),
                    Some(Unit::Count),
                    NOT_REPORTED,
                );
                push_mean(
                    out,
                    &format!("{base}.mean_since_start"),
                    sample,
                    &sum,
                    &count,
                );
            }
            push_energy(out, kind, sample);
            // vLLM reports a fraction; the id is a percentage.
            push_opt(
                out,
                "inference.vllm.kv_cache_usage",
                sample
                    .gauges
                    .get("kv_cache_usage_perc")
                    .map(|f| json!(f * 100.0)),
                Some(Unit::Percent),
                NOT_REPORTED,
            );
            out.push(Reading::unavailable(
                "inference.vllm.prefix_cache_hit_ratio",
                Some(Unit::Percent),
                RATIO_NEEDS_TWO,
            ));
            out.push(Reading::unavailable(
                "inference.vllm.generation_tok_s",
                Some(Unit::TokensPerSecond),
                RATE_NEEDS_TWO,
            ));
            out.push(Reading::unavailable(
                "inference.vllm.prompt_tok_s",
                Some(Unit::TokensPerSecond),
                RATE_NEEDS_TWO,
            ));
        }
        K::Sglang => {
            push_opt(
                out,
                "inference.sglang.model",
                text(&sample.identity.model),
                Some(Unit::Text),
                NOT_REPORTED,
            );
            for (id, name) in [
                (
                    "inference.sglang.prompt_tokens_total",
                    "prompt_tokens_total",
                ),
                (
                    "inference.sglang.generation_tokens_total",
                    "generation_tokens_total",
                ),
            ] {
                push_opt(out, id, counter(name), Some(Unit::Count), NOT_REPORTED);
            }
            for (id, name) in [
                ("inference.sglang.requests_running", "num_running_reqs"),
                ("inference.sglang.requests_waiting", "num_queue_reqs"),
            ] {
                push_opt(out, id, gauge_count(name), Some(Unit::Count), NOT_REPORTED);
            }
            // SGLang reports fractions; these ids are percentages.
            for (id, name) in [
                ("inference.sglang.token_usage", "token_usage"),
                ("inference.sglang.cache_hit_rate", "cache_hit_rate"),
            ] {
                push_opt(
                    out,
                    id,
                    sample.gauges.get(name).map(|f| json!(f * 100.0)),
                    Some(Unit::Percent),
                    NOT_REPORTED,
                );
            }
            push_opt(
                out,
                "inference.sglang.gen_throughput",
                sample.gauges.get("gen_throughput").map(|v| json!(v)),
                Some(Unit::TokensPerSecond),
                NOT_REPORTED,
            );
            push_energy(out, kind, sample);
            out.push(Reading::unavailable(
                "inference.sglang.generation_tok_s",
                Some(Unit::TokensPerSecond),
                RATE_NEEDS_TWO,
            ));
            out.push(Reading::unavailable(
                "inference.sglang.prompt_tok_s",
                Some(Unit::TokensPerSecond),
                RATE_NEEDS_TWO,
            ));
        }
        K::IronWorks | K::OpenAi | K::Anthropic => {}
    }
}

/// One point-in-time read of an IronWorks engine. It is a single sample, so no
/// rate or ratio is derived here: the counters are published, and rates and
/// ratios are reported unavailable with the reason.
fn resolve_ironworks(out: &mut Vec<Reading>, base: &str) {
    use crate::inference::ironworks::{fetch, metrics_url, Tier};
    use serde_json::json;

    let url = crate::inference::redact_urls(&metrics_url(base));
    let sample = match fetch(base, INFERENCE_SNAPSHOT_TIMEOUT) {
        Ok(metrics) => metrics.into_sample(),
        Err(e) => {
            // "Engine running, metrics not enabled" and "no engine answered" are
            // different facts, and each error says which one it is.
            out.push(Reading::unavailable(
                "inference.ironworks.<none>",
                None,
                match &e {
                    crate::inference::SourceError::Unreachable(why) => {
                        format!("no IronWorks engine answered at {url}: {why}")
                    }
                    other => other.summary(&url),
                },
            ));
            return;
        }
    };
    let Some(section) = sample.ironworks.as_ref() else {
        out.push(Reading::unavailable(
            "inference.ironworks.<none>",
            None,
            "the metrics body carried no IronWorks section, so nothing from it is reported",
        ));
        return;
    };

    push_energy(out, crate::inference::ProviderKind::IronWorks, &sample);
    let id = &sample.identity;
    push_opt(
        out,
        "inference.ironworks.engine.model",
        id.model.clone().map(|v| json!(v)),
        Some(Unit::Text),
        "the engine does not report the model it is serving",
    );
    push_opt(
        out,
        "inference.ironworks.engine.backend",
        id.backend.clone().map(|v| json!(v)),
        Some(Unit::Text),
        "the engine does not report its compute backend",
    );

    push_counter(out, &sample, "requests.total", Unit::Count);
    push_opt(
        out,
        "inference.ironworks.requests.active",
        section.requests_active.map(|v| json!(v)),
        Some(Unit::Count),
        FIGURE_ABSENT,
    );

    push_counter(out, &sample, "decode.prompt_tokens_total", Unit::Count);
    push_counter(out, &sample, "decode.completion_tokens_total", Unit::Count);
    out.push(Reading::unavailable(
        "inference.ironworks.decode.prompt_tok_s",
        Some(Unit::TokensPerSecond),
        RATE_NEEDS_TWO,
    ));
    out.push(Reading::unavailable(
        "inference.ironworks.decode.completion_tok_s",
        Some(Unit::TokensPerSecond),
        RATE_NEEDS_TWO,
    ));

    match &section.vram {
        None => out.push(Reading::unavailable(
            "inference.ironworks.tier.vram.<none>",
            None,
            "the engine's metrics carry no VRAM tier object",
        )),
        Some(Tier::NotConfigured { reason }) => out.push(Reading::unavailable(
            "inference.ironworks.tier.vram.<none>",
            None,
            not_configured("the VRAM expert cache", reason),
        )),
        Some(Tier::Configured(v)) => {
            push_opt(
                out,
                "inference.ironworks.tier.vram.policy",
                v.policy.clone().map(|p| json!(p)),
                Some(Unit::Text),
                "the engine does not report its VRAM eviction policy",
            );
            push_opt(
                out,
                "inference.ironworks.tier.vram.experts_resident",
                v.experts_resident.map(|x| json!(x)),
                Some(Unit::Count),
                FIGURE_ABSENT,
            );
            push_opt(
                out,
                "inference.ironworks.tier.vram.capacity_experts",
                v.capacity_experts.map(|x| json!(x)),
                Some(Unit::Count),
                FIGURE_ABSENT,
            );
            push_opt(
                out,
                "inference.ironworks.tier.vram.bytes_resident",
                v.bytes_resident.map(|x| json!(x)),
                Some(Unit::Bytes),
                FIGURE_ABSENT,
            );
            for key in [
                "tier.vram.hits_total",
                "tier.vram.fills_total",
                "tier.vram.bypass_total",
                "tier.vram.not_admitted_total",
                "tier.vram.evictions_total",
                "tier.vram.warm_total",
                "tier.vram.fills_aborted_total",
            ] {
                push_counter(out, &sample, key, Unit::Count);
            }
            push_counter(out, &sample, "tier.vram.fill_bytes_total", Unit::Bytes);
            out.push(Reading::unavailable(
                "inference.ironworks.tier.vram.hit_ratio",
                Some(Unit::Percent),
                RATIO_NEEDS_TWO,
            ));
        }
    }

    match &section.ram {
        None => out.push(Reading::unavailable(
            "inference.ironworks.tier.ram.<none>",
            None,
            "the engine's metrics carry no host RAM tier object",
        )),
        Some(Tier::NotConfigured { reason }) => out.push(Reading::unavailable(
            "inference.ironworks.tier.ram.<none>",
            None,
            not_configured("the host RAM expert cache", reason),
        )),
        Some(Tier::Configured(r)) => {
            push_opt(
                out,
                "inference.ironworks.tier.ram.experts_resident",
                r.experts_resident.map(|x| json!(x)),
                Some(Unit::Count),
                FIGURE_ABSENT,
            );
            push_opt(
                out,
                "inference.ironworks.tier.ram.pinned_bytes",
                r.pinned_bytes.map(|x| json!(x)),
                Some(Unit::Bytes),
                FIGURE_ABSENT,
            );
            for key in [
                "tier.ram.hits_total",
                "tier.ram.misses_total",
                "tier.ram.waits_total",
                "tier.ram.evictions_total",
                "tier.ram.puts_total",
                "tier.ram.discards_total",
                "tier.ram.loads_abandoned_total",
            ] {
                push_counter(out, &sample, key, Unit::Count);
            }
            push_counter(out, &sample, "tier.ram.bytes_loaded_total", Unit::Bytes);
            out.push(Reading::unavailable(
                "inference.ironworks.tier.ram.hit_ratio",
                Some(Unit::Percent),
                RATIO_NEEDS_TWO,
            ));
        }
    }

    match &section.nvme {
        None => out.push(Reading::unavailable(
            "inference.ironworks.tier.nvme.<none>",
            None,
            "the engine's metrics carry no NVMe tier object",
        )),
        Some(Tier::NotConfigured { reason }) => out.push(Reading::unavailable(
            "inference.ironworks.tier.nvme.<none>",
            None,
            not_configured("the NVMe expert store", reason),
        )),
        Some(Tier::Configured(n)) => {
            push_counter(out, &sample, "tier.nvme.reads_total", Unit::Count);
            push_counter(out, &sample, "tier.nvme.bytes_total", Unit::Bytes);
            push_counter(out, &sample, "tier.nvme.batches_total", Unit::Count);
            // The engine reports nanoseconds; the ids say milliseconds, so the
            // value is converted here and the unit is stated, not left implicit.
            let ms = |ns: Option<u64>| ns.map(|v| json!(v as f64 / 1e6));
            push_opt(
                out,
                "inference.ironworks.tier.nvme.inflight_peak",
                n.inflight_peak.map(|v| json!(v)),
                Some(Unit::Count),
                FIGURE_ABSENT,
            );
            push_opt(
                out,
                "inference.ironworks.tier.nvme.latency_p50_ms",
                ms(n.latency_p50_ns),
                Some(Unit::Milliseconds),
                FIGURE_ABSENT,
            );
            push_opt(
                out,
                "inference.ironworks.tier.nvme.latency_p99_ms",
                ms(n.latency_p99_ns),
                Some(Unit::Milliseconds),
                FIGURE_ABSENT,
            );
            push_opt(
                out,
                "inference.ironworks.tier.nvme.latency_max_ms",
                ms(n.latency_max_ns),
                Some(Unit::Milliseconds),
                FIGURE_ABSENT,
            );
            push_opt(
                out,
                "inference.ironworks.tier.nvme.queue_depth",
                n.queue_depth.map(|v| json!(v)),
                Some(Unit::Count),
                "the engine does not report its NVMe queue depth",
            );
        }
    }

    match &section.prefetch {
        None => out.push(Reading::unavailable(
            "inference.ironworks.tier.prefetch.<none>",
            None,
            "the engine's metrics carry no prefetch object; the engine includes one only when an expert store is configured",
        )),
        Some(_) => {
            for key in [
                "tier.prefetch.requested_total",
                "tier.prefetch.scheduled_total",
                "tier.prefetch.dropped_total",
                "tier.prefetch.loaded_total",
                "tier.prefetch.useful_total",
                "tier.prefetch.wasted_total",
                "tier.prefetch.errors_total",
            ] {
                push_counter(out, &sample, key, Unit::Count);
            }
            push_opt(
                out,
                "inference.ironworks.tier.prefetch.queue_peak",
                section
                    .prefetch
                    .as_ref()
                    .and_then(|p| p.queue_peak)
                    .map(|v| json!(v)),
                Some(Unit::Count),
                FIGURE_ABSENT,
            );
        }
    }

    push_opt(
        out,
        "inference.ironworks.memory.host.engine_pinned_bytes",
        section.host_pinned_bytes.map(|v| json!(v)),
        Some(Unit::Bytes),
        "the engine's metrics carry no host memory figure",
    );

    match &section.per_gpu {
        None => out.push(Reading::unavailable(
            "inference.ironworks.gpu.<none>",
            None,
            "the engine's metrics carry no per-GPU memory section",
        )),
        Some(gpus) if gpus.is_empty() => out.push(Reading::unavailable(
            "inference.ironworks.gpu.<none>",
            None,
            "the engine reports no GPU that it is running on",
        )),
        Some(gpus) => {
            let monitors = cached_gpu_identity();
            for gpu in gpus {
                // The engine's device index is not used. Under CUDA_VISIBLE_DEVICES
                // it can differ from the physical index, so the GPU is matched by
                // PCI bus address (UUID as fallback) against IronMonitor's own
                // `gpu.{n}` readings. A GPU that does not match is withheld, not
                // attached to whichever `gpu.{n}` happens to share its number.
                let index = match crate::inference::ironworks::match_gpu(gpu, &monitors) {
                    Ok(n) => n,
                    Err(why) => {
                        out.push(Reading::unavailable(
                            "inference.ironworks.gpu.<unmatched>",
                            None,
                            why,
                        ));
                        continue;
                    }
                };
                let base = format!("inference.ironworks.gpu.{index}");
                push_opt(
                    out,
                    format!("{base}.vram_used_bytes"),
                    gpu.engine_vram_used_bytes.map(|v| json!(v)),
                    Some(Unit::Bytes),
                    FIGURE_ABSENT,
                );
                push_opt(
                    out,
                    format!("{base}.pci_bus_id"),
                    gpu.pci_bus_id.clone().map(|v| json!(v)),
                    Some(Unit::Identifier),
                    "the engine does not report this GPU's PCI bus address",
                );
                push_opt(
                    out,
                    format!("{base}.uuid"),
                    gpu.uuid.clone().map(|v| json!(v)),
                    Some(Unit::Identifier),
                    "the engine does not report this GPU's UUID",
                );
            }
        }
    }
}

/// A counter the engine reported, under its own dotted name. Absent when it did
/// not report it, which is not zero.
fn push_counter(
    out: &mut Vec<Reading>,
    sample: &crate::inference::ProviderSample,
    key: &str,
    unit: Unit,
) {
    push_opt(
        out,
        format!("inference.ironworks.{key}"),
        sample.counters.get(key).map(|v| serde_json::json!(v)),
        Some(unit),
        COUNTER_ABSENT,
    );
}

/// A tier the engine has switched off. The engine's own reason is passed through.
fn not_configured(what: &str, reason: &Option<String>) -> String {
    match reason.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
        Some(why) => why.to_string(),
        None => format!("{what} is not configured on this engine, and the engine gives no reason"),
    }
}

/// IronMonitor's GPUs as the readings so far describe them, by their own `gpu.{n}`
/// index, with the PCI address and UUID each one reported.
///
/// This is what an engine's GPU is joined against. The engine's own device index
/// is not a key here: see `ironworks::match_gpu` for why.
/// IronMonitor's own GPU identifiers — the merged-backend `gpu.{n}` index paired with the
/// adapter's PCI bus id and UUID — as last enumerated by [`resolve_gpu`].
///
/// inference matches an engine's reported GPU against these to find the `gpu.{n}` it is,
/// so the row it publishes lines up with IronMonitor's own. The identifiers are static, so
/// publishing them here (rather than having inference pull the gpu readers into its own
/// pass) lets inference sample on the independent lane. The index is IronMonitor's merged
/// index across every backend, never a single backend's device number, so it stays correct
/// on a machine with GPUs from more than one vendor. `None` until something has enumerated
/// the adapters; see [`cached_gpu_identity`].
static GPU_IDENTITY: GpuIdentityCache = std::sync::Mutex::new(None);

type GpuIdentityCache = std::sync::Mutex<Option<Vec<crate::inference::ironworks::MonitorGpu>>>;

/// Publish the GPU identifiers for inference to match against. Called by [`resolve_gpu`]
/// with the identifiers of the adapters it just enumerated, replacing the previous set.
fn publish_gpu_identity(identities: Vec<crate::inference::ironworks::MonitorGpu>) {
    *GPU_IDENTITY.lock().unwrap_or_else(|e| e.into_inner()) = Some(identities);
}

/// IronMonitor's GPU identifiers as last published by [`resolve_gpu`]. A brief lock, not the
/// reader lock, so inference reads it without serialising against a hardware pass.
///
/// Nothing guarantees the gpu readers have run: `ironmon get inference...` never runs them,
/// and the HTTP server samples only the segments a client asks for. So the first caller to
/// find the cache unfilled enumerates the adapters itself. That reads static identity only,
/// none of the differenced counters the reader lock guards, and happens only once an engine
/// has listed a GPU to match.
fn cached_gpu_identity() -> Vec<crate::inference::ironworks::MonitorGpu> {
    identity_or_load(&GPU_IDENTITY, || {
        let collection = crate::gpu::GpuCollection::auto_detect().ok()?;
        Some(
            collection
                .gpus()
                .iter()
                .enumerate()
                .filter_map(|(index, gpu)| {
                    let info = gpu.static_info().ok()?;
                    monitor_gpu(index, info.pci_bus_id, info.uuid)
                })
                .collect(),
        )
    })
}

/// The cached identifiers, filling an unfilled cache from `load`. A failed load is not
/// cached, so a driver that was not ready is asked again.
fn identity_or_load(
    cache: &GpuIdentityCache,
    load: impl FnOnce() -> Option<Vec<crate::inference::ironworks::MonitorGpu>>,
) -> Vec<crate::inference::ironworks::MonitorGpu> {
    if let Some(known) = &*cache.lock().unwrap_or_else(|e| e.into_inner()) {
        return known.clone();
    }
    // Loaded without the lock, so a slow driver does not block a gpu pass publishing.
    let Some(loaded) = load() else {
        return Vec::new();
    };
    cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert(loaded)
        .clone()
}

/// One adapter's identifiers, or `None` when it has nothing to match on.
fn monitor_gpu(
    index: usize,
    pci_bus_id: Option<String>,
    uuid: Option<String>,
) -> Option<crate::inference::ironworks::MonitorGpu> {
    (pci_bus_id.is_some() || uuid.is_some()).then_some(crate::inference::ironworks::MonitorGpu {
        index,
        pci_bus_id,
        uuid,
    })
}

/// The identifiers of the adapters `resolve_gpu` enumerated, by merged `gpu.{n}` index.
///
/// An adapter whose live query failed still has static identity, so its identifiers are
/// taken from the device's static info; the index is the same enumeration position the
/// `gpu.{n}` rows use.
fn gpu_identities(
    gpus: &[Result<crate::gpu::GpuInfo, crate::Error>],
    monitor: &crate::UnifiedMonitor,
) -> Vec<crate::inference::ironworks::MonitorGpu> {
    gpus.iter()
        .enumerate()
        .filter_map(|(index, gpu)| {
            let (pci_bus_id, uuid) = match gpu {
                Ok(g) => (g.static_info.pci_bus_id.clone(), g.static_info.uuid.clone()),
                Err(_) => {
                    let info = monitor.gpus().gpus().get(index)?.static_info().ok()?;
                    (info.pci_bus_id, info.uuid)
                }
            };
            monitor_gpu(index, pci_bus_id, uuid)
        })
        .collect()
}

/// Find the entity for a concrete id, matching `gpu.0.name` against `gpu.{n}.name`.
fn lookup_template<'a>(ontology: &'a Ontology, concrete: &str) -> Option<&'a Entity> {
    ontology.template_for(concrete)
}

/// Number of processes reported. Enumerating every process would make a snapshot
/// dominated by transient noise, so the list is capped — and the cap is announced as
/// a reading rather than applied silently, because a truncated list that looks
/// complete is its own kind of wrong answer.
const PROCESS_LIMIT: usize = 10;

/// The interval `process.{pid}.cpu` is measured over. Long enough that a
/// scheduler tick is a small fraction of it, short enough not to dominate a
/// snapshot.
const PROCESS_CPU_INTERVAL_MS: u64 = 250;

fn resolve_disk(out: &mut Vec<Reading>) {
    let disks = match crate::disk::enumerate_disks() {
        Ok(d) => d,
        Err(e) => {
            out.push(Reading::unavailable(
                "disk.<none>",
                None,
                format!("disk enumeration failed: {e}"),
            ));
            return;
        }
    };
    if disks.is_empty() {
        out.push(Reading::unavailable(
            "disk.<none>",
            None,
            "no block devices enumerated on this machine",
        ));
        return;
    }

    for (i, disk) in disks.iter().enumerate() {
        let base = format!("disk.{i}");
        match disk.info() {
            Ok(info) => {
                push_opt(
                    out,
                    format!("{base}.model"),
                    info.model.as_deref().map(|m| serde_json::json!(m)),
                    Some(Unit::Text),
                    "the device did not report a model",
                );
                // `capacity > 0` was this resolver compensating for a field
                // that could not say "not read". It can now, and the two cases
                // are finally distinguishable: a device that genuinely reports
                // zero is a different answer from one nobody asked.
                match info.capacity {
                    Some(bytes) if bytes > 0 => out.push(Reading::measured(
                        format!("{base}.capacity"),
                        serde_json::json!(bytes),
                        Some(Unit::Bytes),
                    )),
                    Some(_) => out.push(Reading::unavailable(
                        format!("{base}.capacity"),
                        Some(Unit::Bytes),
                        "device reported zero capacity",
                    )),
                    // Newly expressible: the reader never obtained a capacity,
                    // which the old sentinel could not distinguish from a
                    // device answering zero.
                    None => out.push(Reading::unavailable(
                        format!("{base}.capacity"),
                        Some(Unit::Bytes),
                        "capacity was not read from this device",
                    )),
                }
            }
            Err(e) => {
                for suffix in ["model", "capacity"] {
                    out.push(Reading::unavailable(
                        format!("{base}.{suffix}"),
                        None,
                        format!("device info read failed: {e}"),
                    ));
                }
            }
        }

        // Throughput is documented as calculated from recent samples. One sample is
        // not two, so a single-shot query legitimately has none.
        match disk.io_stats() {
            Ok(io) => {
                push_opt(
                    out,
                    format!("{base}.read_rate"),
                    io.read_throughput.map(|v| serde_json::json!(v)),
                    Some(Unit::BytesPerSecond),
                    "a throughput needs two samples; this query took one",
                );
                push_opt(
                    out,
                    format!("{base}.write_rate"),
                    io.write_throughput.map(|v| serde_json::json!(v)),
                    Some(Unit::BytesPerSecond),
                    "a throughput needs two samples; this query took one",
                );
            }
            Err(e) => {
                for suffix in ["read_rate", "write_rate"] {
                    out.push(Reading::unavailable(
                        format!("{base}.{suffix}"),
                        Some(Unit::BytesPerSecond),
                        format!("I/O statistics read failed: {e}"),
                    ));
                }
            }
        }

        resolve_disk_health(out, &base, disk.as_ref());
    }
}

/// Health, SMART and NVMe entities for one drive.
///
/// Split out because the three readers fail independently and each has its own
/// reason to have nothing to say — a SATA drive has no NVMe log page, an NVMe
/// drive has no sector reallocation concept, and a USB bridge may tunnel neither.
/// An agent needs those told apart, so each absence carries the reason rather than
/// the row being omitted.
fn resolve_disk_health(out: &mut Vec<Reading>, base: &str, disk: &dyn crate::disk::DiskDevice) {
    // Spelled out rather than derived from `{:?}`, which lowercases `NvmeSsd` to
    // `nvmessd` — a token no reader would guess and no id elsewhere resembles.
    use crate::disk::DiskType;
    let kind = match disk.disk_type() {
        DiskType::NvmeSsd => Some("nvme_ssd"),
        DiskType::SataSsd => Some("sata_ssd"),
        DiskType::SataHdd => Some("sata_hdd"),
        DiskType::Scsi => Some("scsi"),
        DiskType::Usb => Some("usb"),
        DiskType::Virtual => Some("virtual"),
        DiskType::Unknown => None,
    };
    push_opt(
        out,
        format!("{base}.kind"),
        kind.map(|k| serde_json::json!(k)),
        Some(Unit::Text),
        "the platform did not classify this device's transport or medium",
    );

    match disk.info() {
        Ok(info) => push_opt(
            out,
            format!("{base}.serial"),
            info.serial.as_ref().map(|s| serde_json::json!(s)),
            Some(Unit::Text),
            "the platform did not disclose a serial number for this device",
        ),
        Err(e) => out.push(Reading::unavailable(
            format!("{base}.serial"),
            Some(Unit::Text),
            format!("device info read failed: {e}"),
        )),
    }

    // `Unknown` is the absence of a verdict, not a verdict of "unknown". Passing it
    // through as a measured string would let an agent record a health check it
    // never actually got — the same shape as reporting an access error as 0 °C.
    use crate::disk::DiskHealth;
    match disk.health() {
        Ok(DiskHealth::Unknown) => out.push(Reading::unavailable(
            format!("{base}.health"),
            Some(Unit::Text),
            "no counter this device exposes yielded a health verdict",
        )),
        Ok(h) => push_text(
            out,
            format!("{base}.health"),
            &format!("{h:?}").to_lowercase(),
        ),
        Err(e) => out.push(Reading::unavailable(
            format!("{base}.health"),
            Some(Unit::Text),
            format!("health read failed: {e}"),
        )),
    }

    const SMART_FIELDS: [&str; 7] = [
        "temperature",
        "smart.passed",
        "smart.power_on_hours",
        "smart.power_cycles",
        "smart.reallocated_sectors",
        "smart.pending_sectors",
        "smart.uncorrectable_sectors",
    ];

    match disk.smart_info() {
        Ok(s) => {
            // Each absence below is explained by *which source answered*, which
            // `SmartInfo` now carries. Before it, every one of these was a claim
            // about the drive -- "the drive did not report a power cycle count",
            // "this device exposes no thermal sensor" -- made without knowing
            // whether the drive had been asked. On this machine's USB drive none
            // of them had: its counters come from
            // `Get-StorageReliabilityCounter`, which fails unelevated for every
            // disk here, so four absences blamed a device that was never
            // consulted.
            use crate::disk::SmartSource;
            let from_the_drive = matches!(
                s.source,
                SmartSource::NvmeLogPage | SmartSource::AtaAttributes
            );
            let counter_absent = |what: &str| -> String {
                if from_the_drive {
                    format!("the drive did not report a {what}")
                } else {
                    format!(
                        "no {what} was read: this drive's counters come from the \
                         operating system's storage stack rather than from the \
                         drive -- `Get-StorageReliabilityCounter` on Windows, which \
                         needs Administrator -- and it returned nothing here. The \
                         drive was not asked"
                    )
                }
            };

            push_opt(
                out,
                format!("{base}.temperature"),
                s.temperature.map(|t| serde_json::json!(t)),
                Some(Unit::Celsius),
                if from_the_drive {
                    "this device exposes no thermal sensor"
                } else {
                    "no temperature was read: it would come from the storage \
                     stack's reliability counters, which returned nothing here. \
                     Whether the device has a sensor is not established either way"
                },
            );
            push_opt(
                out,
                format!("{base}.smart.passed"),
                s.passed.map(|v| serde_json::json!(v)),
                None,
                concat!(
                    "the drive's own verdict was not obtained: neither the NVMe ",
                    "critical warning bits nor the ATA failure prediction was ",
                    "readable, and this field is not a judgement computed from ",
                    "the counters"
                ),
            );
            push_opt(
                out,
                format!("{base}.smart.power_on_hours"),
                s.power_on_hours.map(|v| serde_json::json!(v)),
                Some(Unit::Hours),
                &counter_absent("power-on hour count"),
            );
            push_opt(
                out,
                format!("{base}.smart.power_cycles"),
                s.power_cycle_count.map(|v| serde_json::json!(v)),
                Some(Unit::Count),
                &counter_absent("power cycle count"),
            );
            // NVMe has no sector reallocation concept. Reporting 0 here would
            // assert a clean count that was never measured, which is exactly the
            // substitution this module exists to refuse.
            //
            // The reason said "not an NVMe concept; on ATA, the drive did not
            // report attribute 5" for every drive -- a disjunction that names two
            // situations and says which applies to neither. The source says.
            let sector_absent = |attribute: u8, what: &str| -> String {
                match s.source {
                    SmartSource::NvmeLogPage => format!(
                        "not an NVMe concept: this drive answered from its NVMe \
                         SMART/Health log page, which has no {what} -- attribute \
                         {attribute} is an ATA notion and does not exist here"
                    ),
                    SmartSource::AtaAttributes => format!(
                        "the drive returned an ATA attribute table of {} attributes \
                         and none of them is {attribute} ({what})",
                        s.attributes.len()
                    ),
                    SmartSource::StorageStack => format!(
                        "no {what} was read: no ATA attribute table was obtained \
                         from this drive at all, so attribute {attribute} was \
                         neither present nor absent -- it was never looked for"
                    ),
                }
            };
            push_opt(
                out,
                format!("{base}.smart.reallocated_sectors"),
                s.reallocated_sectors.map(|v| serde_json::json!(v)),
                Some(Unit::Count),
                &sector_absent(5, "reallocated sector count"),
            );
            push_opt(
                out,
                format!("{base}.smart.pending_sectors"),
                s.pending_sectors.map(|v| serde_json::json!(v)),
                Some(Unit::Count),
                &sector_absent(197, "pending sector count"),
            );
            push_opt(
                out,
                format!("{base}.smart.uncorrectable_sectors"),
                s.uncorrectable_sectors.map(|v| serde_json::json!(v)),
                Some(Unit::Count),
                &counter_absent("uncorrectable sector count"),
            );
        }
        Err(e) => {
            // On Windows this is the unelevated case for devices that reach the
            // WMI fallback, and the error says so. Naming the reason is the whole
            // point: a caller can tell "needs elevation" from "no such sensor".
            for suffix in SMART_FIELDS {
                out.push(Reading::unavailable(
                    format!("{base}.{suffix}"),
                    None,
                    format!("SMART read failed: {e}"),
                ));
            }
        }
    }

    const NVME_FIELDS: [&str; 6] = [
        "nvme.version",
        "nvme.percentage_used",
        "nvme.data_units_written",
        "nvme.data_units_read",
        "nvme.power_state",
        "nvme.critical_warnings",
    ];

    match disk.nvme_info() {
        Ok(n) => {
            push_opt(
                out,
                format!("{base}.nvme.version"),
                n.nvme_version.as_ref().map(|v| serde_json::json!(v)),
                Some(Unit::Text),
                "the controller did not report a specification version",
            );
            push_opt(
                out,
                format!("{base}.nvme.percentage_used"),
                n.percentage_used.map(|v| serde_json::json!(v)),
                Some(Unit::Percent),
                "the controller did not report a wear figure",
            );
            push_opt(
                out,
                format!("{base}.nvme.data_units_written"),
                n.data_units_written.map(|v| serde_json::json!(v)),
                Some(Unit::Count),
                "the controller did not report a written data unit count",
            );
            push_opt(
                out,
                format!("{base}.nvme.data_units_read"),
                n.data_units_read.map(|v| serde_json::json!(v)),
                Some(Unit::Count),
                "the controller did not report a read data unit count",
            );
            push_opt(
                out,
                format!("{base}.nvme.power_state"),
                n.power_state.map(|v| serde_json::json!(v)),
                Some(Unit::Count),
                "the controller does not implement Get Features for power management",
            );
            push_opt(
                out,
                format!("{base}.nvme.critical_warnings"),
                n.critical_warnings.map(|v| serde_json::json!(v)),
                Some(Unit::Count),
                "the controller did not serve the SMART/Health log page",
            );
        }
        Err(e) => {
            // `NotSupported` here is the device declining the NVMe protocol, which
            // is how a SATA or USB device answers. That is a fact about the device,
            // not a failure of the query, and the note says which.
            for suffix in NVME_FIELDS {
                out.push(Reading::unavailable(
                    format!("{base}.{suffix}"),
                    None,
                    format!("no NVMe controller data: {e}"),
                ));
            }
        }
    }
}

fn resolve_network(out: &mut Vec<Reading>) {
    let mut monitor = match crate::network_monitor::NetworkMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            out.push(Reading::unavailable(
                "network.<none>",
                None,
                format!("network monitor unavailable: {e}"),
            ));
            return;
        }
    };
    let interfaces = match monitor.interfaces() {
        Ok(i) => i,
        Err(e) => {
            out.push(Reading::unavailable(
                "network.<none>",
                None,
                format!("interface enumeration failed: {e}"),
            ));
            return;
        }
    };
    if interfaces.is_empty() {
        out.push(Reading::unavailable(
            "network.<none>",
            None,
            "no network interfaces enumerated",
        ));
        return;
    }

    for iface in &interfaces {
        let base = format!("network.{}", id_segment(&iface.name));

        out.push(Reading::measured(
            format!("{base}.rx_bytes"),
            serde_json::json!(iface.rx_bytes),
            Some(Unit::Bytes),
        ));
        out.push(Reading::measured(
            format!("{base}.tx_bytes"),
            serde_json::json!(iface.tx_bytes),
            Some(Unit::Bytes),
        ));

        // The counters above are cumulative. Reporting them as a rate would be the
        // same category of error as calling a spec constant a measurement.
        for dir in ["rx", "tx"] {
            out.push(Reading::unavailable(
                format!("{base}.{dir}_rate"),
                Some(Unit::BytesPerSecond),
                "a rate needs two samples; this query took one — differentiate \
                 rx_bytes/tx_bytes across two snapshots",
            ));
        }

        push_opt(
            out,
            format!("{base}.link_speed"),
            iface.speed_mbps.map(|s| serde_json::json!(s)),
            Some(Unit::MegabitsPerSecond),
            "driver reports no negotiated link rate for this interface",
        );
    }
}

fn resolve_process(out: &mut Vec<Reading>) {
    let mut monitor = match crate::process_monitor::ProcessMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            out.push(Reading::unavailable(
                "process.<none>",
                None,
                format!("process monitor unavailable: {e}"),
            ));
            return;
        }
    };
    // Two samples, so `cpu` is what its entity says: the share over an
    // interval. One sample from a fresh monitor gave each process's lifetime
    // average instead -- CPU time since it started, over how long it has run --
    // published as a measurement of now. A process started days ago and busy
    // for the last minute read as idle.
    if let Err(e) = monitor.sample_cpu_times() {
        out.push(Reading::unavailable(
            "process.<none>",
            None,
            format!("process enumeration failed: {e}"),
        ));
        return;
    }
    std::thread::sleep(std::time::Duration::from_millis(PROCESS_CPU_INTERVAL_MS));
    let procs = match monitor.processes_by_memory() {
        Ok(p) => p,
        Err(e) => {
            out.push(Reading::unavailable(
                "process.<none>",
                None,
                format!("process enumeration failed: {e}"),
            ));
            return;
        }
    };
    if procs.is_empty() {
        out.push(Reading::unavailable(
            "process.<none>",
            None,
            "no processes enumerated",
        ));
        return;
    }

    let total = procs.len();
    for p in procs.iter().take(PROCESS_LIMIT) {
        let base = format!("process.{}", p.pid);
        push_text(out, format!("{base}.name"), &p.name);
        // `None` for a process with no earlier sample to difference against,
        // which this pushed as a measured null.
        push_opt(
            out,
            format!("{base}.cpu"),
            p.cpu_percent.map(|c| serde_json::json!(c)),
            Some(Unit::Percent),
            concat!(
                "the process started within the sampling interval, so there is no ",
                "earlier sample to measure its CPU share against"
            ),
        );
        out.push(Reading::measured(
            format!("{base}.memory"),
            serde_json::json!(p.memory_bytes),
            Some(Unit::Bytes),
        ));
    }

    // Announce the truncation. A capped list presented as complete would let an agent
    // conclude a process is absent when it was merely ranked eleventh.
    if total > PROCESS_LIMIT {
        out.push(Reading::unavailable(
            "process.<truncated>",
            Some(Unit::Count),
            format!(
                "{total} processes exist; this snapshot reports the {PROCESS_LIMIT} \
                 largest by memory. Absence from this list is not absence from the \
                 machine — use `ironmon cli processes` for the full table"
            ),
        ));
    }
}

fn resolve_thermal(out: &mut Vec<Reading>) {
    let temps = match crate::motherboard::get_system_temperatures() {
        Ok(t) => t,
        Err(e) => {
            out.push(Reading::unavailable(
                "thermal.<none>",
                Some(Unit::Celsius),
                format!("temperature read failed: {e}"),
            ));
            return;
        }
    };

    for (name, value) in [
        ("cpu", temps.cpu),
        ("gpu", temps.gpu),
        ("motherboard", temps.motherboard),
    ] {
        match value {
            Some(v) => out.push(Reading::measured(
                format!("thermal.{name}.temperature"),
                serde_json::json!(v),
                Some(Unit::Celsius),
            )),
            None => out.push(Reading::unavailable(
                format!("thermal.{name}.temperature"),
                Some(Unit::Celsius),
                "no sensor exposed for this component — on Windows most board \
                 sensors require a signed kernel driver, and a virtual machine \
                 usually exposes none at all",
            )),
        }
    }

    for (device, value) in temps.storage.iter().chain(temps.network.iter()) {
        out.push(Reading::measured(
            format!("thermal.{}.temperature", id_segment(device)),
            serde_json::json!(value),
            Some(Unit::Celsius),
        ));
    }

    // There is deliberately no `thermal.<none>` row when every sensor comes back
    // empty. `<none>` means the domain enumerated nothing, and this resolver always
    // enumerates cpu, gpu and motherboard — it emits an `unavailable` row for each,
    // which states the same fact per component and more precisely. Emitting both
    // produced a snapshot that said "the domain enumerated nothing" beside three
    // thermal rows. It only showed up on a machine where no sensor reads at all,
    // which is why the first macOS CI run found it and no Windows run ever did.
    //
    // The read-failure path above still emits `<none>`, and correctly: it returns
    // before pushing anything, so nothing contradicts it.
}

/// Attached displays.
fn resolve_displays(out: &mut Vec<Reading>) {
    let monitor = match crate::display::DisplayMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            out.push(Reading::unavailable(
                "board.display.<none>",
                None,
                format!("display enumeration failed: {e}"),
            ));
            return;
        }
    };

    let displays = monitor.displays();
    if displays.is_empty() {
        out.push(Reading::unavailable(
            "board.display.<none>",
            None,
            concat!(
                "no display is attached, or none is visible to this session — a ",
                "headless server and a locked-down service account both look like this",
            ),
        ));
        return;
    }

    for (i, d) in displays.iter().enumerate() {
        let base = format!("board.display.{i}");
        push_opt(
            out,
            format!("{base}.name"),
            d.name.as_ref().map(|n| serde_json::json!(n)),
            Some(Unit::Text),
            "this display publishes no name",
        );
        push_opt(
            out,
            format!("{base}.connector"),
            d.connector.as_ref().map(|c| serde_json::json!(c)),
            Some(Unit::Text),
            "the platform gave this display no connector name",
        );
        push_id(
            out,
            format!("{base}.connection"),
            &format!("{:?}", d.connection).to_lowercase(),
        );
        // A display is not zero pixels wide. This used to filter `> 0` because
        // the reader wrote zeros for a monitor whose mode it could not read;
        // the fields are `Option` now, so the absence arrives here intact
        // instead of being reconstructed from a sentinel. The zero guard stays
        // because a reader could still produce one, and it would mean the same
        // thing.
        const NOT_A_MODE: &str = "the display is attached and its current mode was not readable; zero is not a resolution";
        push_opt(
            out,
            format!("{base}.width"),
            d.width.filter(|w| *w > 0).map(|w| serde_json::json!(w)),
            Some(Unit::Count),
            NOT_A_MODE,
        );
        push_opt(
            out,
            format!("{base}.height"),
            d.height.filter(|h| *h > 0).map(|h| serde_json::json!(h)),
            Some(Unit::Count),
            NOT_A_MODE,
        );
        push_opt(
            out,
            format!("{base}.refresh_rate"),
            d.refresh_rate
                .filter(|r| *r > 0.0)
                .map(|r| serde_json::json!(r)),
            Some(Unit::Hertz),
            NOT_A_MODE,
        );
        push_opt(
            out,
            format!("{base}.primary"),
            d.is_primary.map(|p| serde_json::json!(p)),
            None,
            "the platform reports no primary flag for this display",
        );
    }
}

/// Platform sensor devices — ambient light, accelerometer, orientation.
///
/// Not the board temperature sensors, which resolve under `thermal`. A desktop
/// reporting none is the common case and a true reading, so the diagnostic
/// distinguishes that from a query that could not be made at all.
fn resolve_sensors(out: &mut Vec<Reading>) {
    let monitor = match crate::sensors::SensorMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            out.push(Reading::unavailable(
                "board.sensor.<none>",
                None,
                format!("sensor enumeration failed: {e}"),
            ));
            return;
        }
    };

    let items = monitor.sensors();
    if items.is_empty() {
        out.push(Reading::unavailable(
            "board.sensor.<none>",
            None,
            match monitor.note() {
                Some(why) => why.to_string(),
                // No note and no items: the enumeration ran and this machine has
                // none, which is the ordinary case on a desktop.
                None => "the platform enumerated no sensors on this machine".to_string(),
            },
        ));
        return;
    }

    for (i, sensor) in items.iter().enumerate() {
        let base = format!("board.sensor.{i}");
        push_text(out, format!("{base}.name"), &sensor.name);
        push_id(
            out,
            format!("{base}.type"),
            &format!("{:?}", sensor.sensor_type).to_lowercase(),
        );
        // Only a read flag is a measurement. Where the platform does not say,
        // the reading is unavailable, not `false` and not `true`.
        out.push(match sensor.active {
            Some(active) => {
                Reading::measured(format!("{base}.active"), serde_json::json!(active), None)
            }
            None => Reading::unavailable(
                format!("{base}.active"),
                None,
                "this platform does not report whether the sensor is active",
            ),
        });
    }
}

/// Whether a string is a PCI address in either of the two forms that appear.
///
/// Domain-qualified `0000:03:00.0` and the bare `03:00.0` are both accepted;
/// anything else -- a Windows device instance path, a SCSI target triple, an
/// empty string -- is not. The check is deliberately shallow: it exists to stop
/// a value being published under a name that promises a PCI bus when it names
/// something else, not to validate that the address points at a real device.
fn looks_like_pci_address(value: &str) -> bool {
    let value = value.trim();
    let (bus_dev, function) = match value.rsplit_once('.') {
        Some(parts) => parts,
        None => return false,
    };
    if function.is_empty() || !function.chars().all(|c| c.is_ascii_hexdigit()) {
        return false;
    }
    let fields: Vec<&str> = bus_dev.split(':').collect();
    if !matches!(fields.len(), 2 | 3) {
        return false;
    }
    fields
        .iter()
        .all(|f| !f.is_empty() && f.chars().all(|c| c.is_ascii_hexdigit()))
}

/// The controllers the disks are attached to.
fn resolve_storage_controllers(out: &mut Vec<Reading>) {
    let monitor = match crate::storage_controller::StorageControllerMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            out.push(Reading::unavailable(
                "disk.controller.<none>",
                None,
                format!("storage controllers could not be enumerated here: {e}"),
            ));
            return;
        }
    };

    let controllers = monitor.controllers();
    if controllers.is_empty() {
        out.push(Reading::unavailable(
            "disk.controller.<none>",
            None,
            "controller enumeration succeeded and found none, which on a machine with \
             disks means the enumeration is incomplete rather than that the disks are \
             attached to nothing",
        ));
        return;
    }

    for (i, c) in controllers.iter().enumerate() {
        let base = format!("disk.controller.{i}");
        push_text(out, format!("{base}.name"), &c.name);
        push_text(out, format!("{base}.vendor"), &c.vendor);
        push_text(out, format!("{base}.model"), &c.model);
        push_opt(
            out,
            format!("{base}.driver"),
            c.driver.as_deref().map(|d| serde_json::json!(d)),
            Some(Unit::Identifier),
            "the platform reports no driver for this controller",
        );
        // `Unknown` means no evidence matched the controller, which is an
        // absence, not an interface named "Unknown".
        push_opt(
            out,
            format!("{base}.interface"),
            (c.interface != crate::storage_controller::StorageInterface::Unknown)
                .then(|| serde_json::json!(format!("{:?}", c.interface))),
            Some(Unit::Identifier),
            "no evidence in the platform's controller data identifies this controller's interface",
        );
        // Windows fills this field with a device instance path --
        // `ROOT\\SPACEPORT\\0000` for a Storage Spaces controller -- which is
        // not a PCI address and cannot be joined against `pci.*`. Publishing it
        // under a name that says PCI would send a consumer looking for a link
        // width to a bus the device is not on. Only a value that looks like one
        // is published as one, and the rest arrive as an absence naming what
        // was actually found.
        push_opt(
            out,
            format!("{base}.pci_address"),
            looks_like_pci_address(&c.pci_address).then(|| serde_json::json!(c.pci_address)),
            Some(Unit::Identifier),
            if c.pci_address.trim().is_empty() {
                "this controller reports no bus address".to_string()
            } else {
                format!(
                    "the platform reports `{}` for this controller, which is not a PCI \
                     address and cannot be joined against `pci.*`",
                    c.pci_address.trim()
                )
            }
            .as_str(),
        );
        push_opt(
            out,
            format!("{base}.ports"),
            c.ports.filter(|n| *n > 0).map(|n| serde_json::json!(n)),
            Some(Unit::Count),
            "this controller reports no port count",
        );
    }
}

/// The current value of every setting this build can write.
///
/// `EntityKind::Setting` entities are generated from the apply-handler registry,
/// and nothing read them: `cpu.setting.active_scheme_guid` was published as "no
/// resolver bound on this build — the entity is defined but IronMonitor does not yet
/// read it here" **while `ironmon profile explain active_scheme_guid` printed the
/// GUID from `profile::cpu` in the same binary**. Two surfaces over one machine,
/// disagreeing about whether the machine could be read at all.
///
/// `read_current` is the same call `ApplyHandler` uses to record what a write
/// overwrote, through the same retry that keeps a transient failure from being
/// mistaken for an unreadable setting. A handler that does not implement it is
/// one-way by construction — it can change the machine and cannot say what the
/// machine currently says — and that is what the absence reports.
/// The id segments [`resolve_settings`] emits on this platform: the domain of each write
/// handler's subsystem. The handlers differ by platform (Linux sysfs writes gpu and cpu
/// settings, Windows writes a cpu setting), so the list comes from the handler table rather
/// than from a hand-written line.
fn settings_segments() -> Vec<&'static str> {
    crate::profile::apply::builtin_handlers()
        .iter()
        .map(|handler| super::setting_domain(handler.subsystem()).as_str())
        .collect()
}

fn resolve_settings(out: &mut Vec<Reading>) {
    for handler in crate::profile::apply::builtin_handlers() {
        let id = format!(
            "{}.setting.{}",
            super::setting_domain(handler.subsystem()).as_str(),
            handler.setting_id()
        );
        match crate::profile::apply::read_current_with_retry(handler.as_ref()) {
            // `Unreadable` carries its own reason and is not a value: rendering
            // it would publish the string "<unreadable: ...>" as the setting.
            Some(crate::profile::SettingValue::Unreadable(why)) => out.push(Reading::unavailable(
                id,
                Some(Unit::Identifier),
                format!("the handler for this setting reported it unreadable: {why}"),
            )),
            Some(value) => {
                // Every setting entity is declared `Unit::Identifier`, because a
                // setting's value space is its own -- a governor name, a GUID, a
                // frequency. The rendering here is exact for each variant;
                // `Display` is not used, because it decorates a `Uint` with its
                // hex form, and "3 (0x3)" is a label rather than a value.
                use crate::profile::SettingValue as V;
                let text = match &value {
                    V::Bool(b) => b.to_string(),
                    V::Int(i) => i.to_string(),
                    V::Uint(u) => u.to_string(),
                    V::Float(x) => x.to_string(),
                    V::Text(s) | V::Hex(s) => s.clone(),
                    V::Unreadable(_) => unreachable!("handled above"),
                };
                push_id(out, id, &text);
            }
            None => out.push(Reading::unavailable(
                id,
                Some(Unit::Identifier),
                concat!(
                    "this setting has a write handler and no reader: the handler ",
                    "implements no `read_current`, so IronMonitor can change it and ",
                    "cannot say what it currently holds. That also makes the ",
                    "write one-way -- `revert_setting` refuses rather than ",
                    "writing a default it never read"
                ),
            )),
        }
    }
}

/// Operating system power plans, and which one is in force.
fn resolve_power_profiles(out: &mut Vec<Reading>) {
    let monitor = match crate::power_profile::PowerProfileMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            out.push(Reading::unavailable(
                "power.profile.<none>",
                None,
                format!("power plans could not be enumerated here: {e}"),
            ));
            return;
        }
    };

    let plans = monitor.power_plans();
    if plans.is_empty() {
        out.push(Reading::unavailable(
            "power.profile.<none>",
            None,
            "no power plan was enumerated; this platform may manage power without \
             presenting named plans",
        ));
        return;
    }

    for (i, p) in plans.iter().enumerate() {
        let base = format!("power.profile.{i}");
        push_text(out, format!("{base}.name"), &p.name);
        out.push(Reading::measured(
            format!("{base}.active"),
            serde_json::json!(p.active),
            None,
        ));
    }
}

/// Hardware video encode and decode, each row carrying how it was learned.
///
/// The reader distinguishes a capability it asked the driver about from one it
/// concluded from the GPU model, and that distinction survives into the
/// provenance of every reading below. It is the one place in this module where
/// the provenance is chosen per row rather than per entity, and it is the
/// clearest illustration of why the field exists: an inferred AV1 encode
/// capability and a queried one look identical until you ask where each came
/// from, and only one of them will still be true after a driver update.
fn resolve_codecs(out: &mut Vec<Reading>) {
    use crate::codec::{BitDepth, CapabilitySource, MaxResolution};

    let monitor = match crate::codec::CodecMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            out.push(Reading::unavailable(
                "gpu.codec.<none>",
                None,
                format!("hardware codec support could not be determined here: {e}"),
            ));
            return;
        }
    };

    let caps = monitor.capabilities();
    let unmatched = monitor.unmatched_gpus();
    if caps.is_empty() {
        let reason = if unmatched.is_empty() {
            "no hardware codec capability was found; the GPU may have no media engine".to_string()
        } else {
            unmatched_reason(unmatched)
        };
        out.push(Reading::unavailable("gpu.codec.<none>", None, reason));
        return;
    }

    for (i, c) in caps.iter().enumerate() {
        let base = format!("gpu.codec.{i}");
        let queried = c.source == CapabilitySource::DirectQuery;

        // Every identity field on this row is exactly as good as the row's
        // source. Pushing them all as measured would have hidden that behind a
        // `confidence` number a consumer has to remember to read.
        let push_str = |out: &mut Vec<Reading>, id: String, v: &str| {
            if queried {
                push_id(out, id, v);
            } else {
                push_spec_id(out, id, v);
            }
        };

        if queried {
            push_text(out, format!("{base}.device"), &c.device);
        } else {
            push_spec_text(out, format!("{base}.device"), &c.device);
        }
        push_str(out, format!("{base}.codec"), &format!("{:?}", c.codec));
        push_str(
            out,
            format!("{base}.direction"),
            &format!("{:?}", c.direction),
        );
        push_str(out, format!("{base}.engine"), &c.engine);
        // `Unknown` is an absence, so it is not published as the text "Unknown".
        match &c.max_resolution {
            Some(res) if *res != MaxResolution::Unknown => {
                push_str(out, format!("{base}.max_resolution"), &format!("{res:?}"))
            }
            _ => out.push(Reading::unavailable(
                format!("{base}.max_resolution"),
                Some(Unit::Identifier),
                "the platform reports no frame class for this engine, and none is inferred",
            )),
        }

        // Pixel dimensions for the frame class. A table, and declared as one:
        // the class is what the reader knows, and these two are what a consumer
        // sizing a buffer actually needs.
        let pixels = match &c.max_resolution {
            Some(MaxResolution::SD) => Some((720, 480)),
            Some(MaxResolution::HD) => Some((1280, 720)),
            Some(MaxResolution::FullHD) => Some((1920, 1080)),
            Some(MaxResolution::QHD) => Some((2560, 1440)),
            Some(MaxResolution::UHD4K) => Some((3840, 2160)),
            Some(MaxResolution::UHD8K) => Some((7680, 4320)),
            Some(MaxResolution::Unknown) | None => None,
        };
        match pixels {
            Some((w, h)) => {
                out.push(Reading::derived(
                    format!("{base}.max_width"),
                    serde_json::json!(w),
                    Some(Unit::Count),
                ));
                out.push(Reading::derived(
                    format!("{base}.max_height"),
                    serde_json::json!(h),
                    Some(Unit::Count),
                ));
            }
            None => {
                for suffix in ["max_width", "max_height"] {
                    out.push(Reading::unavailable(
                        format!("{base}.{suffix}"),
                        Some(Unit::Count),
                        "the engine reports no frame class, so no dimensions follow from it",
                    ));
                }
            }
        }

        let depth = match c.max_bit_depth {
            BitDepth::Bit8 => Some(8),
            BitDepth::Bit10 => Some(10),
            BitDepth::Bit12 => Some(12),
            BitDepth::Unknown => None,
        };
        match depth {
            Some(d) if queried => out.push(Reading::measured(
                format!("{base}.max_bit_depth"),
                serde_json::json!(d),
                Some(Unit::Count),
            )),
            Some(d) => out.push(Reading::spec(
                format!("{base}.max_bit_depth"),
                serde_json::json!(d),
                Some(Unit::Count),
            )),
            None => out.push(Reading::unavailable(
                format!("{base}.max_bit_depth"),
                Some(Unit::Count),
                "the engine reports no bit depth",
            )),
        }

        // The comment that used to sit here said this figure was "arithmetic
        // over the engine generation". There was no arithmetic: `max_fps` was
        // the literal 60 at every construction site, so the `0 =>` arm that
        // guarded it was unreachable and the entity's declared derivation from
        // `codec` and `max_resolution` described a computation that did not
        // exist. Nothing fills the field now, and the entity is declared
        // `Unavailable` to match; a reader that learns a real frame rate has to
        // re-declare it, with the inputs it actually consumes.
        push_opt(
            out,
            format!("{base}.max_fps"),
            c.max_fps.map(|fps| serde_json::json!(fps)),
            Some(Unit::Count),
            "no driver reports a frame rate and this crate does not estimate one",
        );
        // The reader's confidence is a 0.0-1.0 fraction and the entity declares
        // a percentage, so it is scaled here rather than at the consumer, where
        // a 1.0 would read as one percent.
        out.push(Reading::derived(
            format!("{base}.confidence"),
            serde_json::json!(c.confidence * 100.0),
            Some(Unit::Percent),
        ));
    }

    // A GPU the name rules did not place has no rows above. Say so, rather than
    // letting its absence read as a GPU with no media engine.
    if !unmatched.is_empty() {
        out.push(Reading::unavailable(
            "gpu.codec.<none>",
            None,
            unmatched_reason(unmatched),
        ));
    }
}

/// Reason for a GPU that the codec reader could not place from its model name.
fn unmatched_reason(names: &[String]) -> String {
    format!(
        "no codec rules match {}; the model name does not place it in a generation this reader knows",
        names.join(", ")
    )
}

/// Keyboards, pointing devices and controllers, as attached right now.
fn resolve_input(out: &mut Vec<Reading>) {
    let monitor = match crate::input::InputMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            out.push(Reading::unavailable(
                "board.input.<none>",
                None,
                format!("input devices could not be enumerated here: {e}"),
            ));
            return;
        }
    };

    let devices = monitor.devices();
    if devices.is_empty() {
        out.push(Reading::unavailable(
            "board.input.<none>",
            None,
            "input enumeration succeeded and found no device, which is ordinary on a \
             headless machine",
        ));
        return;
    }

    for (i, d) in devices.iter().enumerate() {
        let base = format!("board.input.{i}");
        push_text(out, format!("{base}.name"), &d.name);
        // Absent where the platform did not report a type. It used to be the
        // name-derived class, with Mouse for any name the match missed.
        push_opt(
            out,
            format!("{base}.type"),
            d.device_type.map(|t| serde_json::json!(format!("{t:?}"))),
            Some(Unit::Identifier),
            "the platform did not report what kind of device this is",
        );
        push_id(
            out,
            format!("{base}.interface"),
            &format!("{:?}", d.interface),
        );
        push_text(out, format!("{base}.vendor"), &d.vendor);
        push_text(out, format!("{base}.product"), &d.product);
        push_opt(
            out,
            format!("{base}.active"),
            d.is_active.map(|a| serde_json::json!(a)),
            None,
            "the platform did not report whether this device is connected and usable",
        );
    }
}

/// Audio endpoints, in whichever direction they carry sound.
fn resolve_audio(out: &mut Vec<Reading>) {
    let monitor = match crate::audio::AudioMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            out.push(Reading::unavailable(
                "board.audio.<none>",
                None,
                format!("audio endpoints could not be enumerated here: {e}"),
            ));
            return;
        }
    };

    let devices = monitor.devices();
    if devices.is_empty() {
        out.push(Reading::unavailable(
            "board.audio.<none>",
            None,
            "audio enumeration succeeded and found no endpoint",
        ));
        return;
    }

    for (i, d) in devices.iter().enumerate() {
        let base = format!("board.audio.{i}");
        push_opt(
            out,
            format!("{base}.name"),
            d.name
                .as_deref()
                .filter(|n| !n.trim().is_empty())
                .map(|n| serde_json::json!(n)),
            Some(Unit::Text),
            "the platform gave this endpoint no name",
        );
        // Absent when the platform did not establish the direction, which is not
        // the same as an endpoint that plays. Publishing `Output` for every device
        // the platform did not classify was a guess.
        push_opt(
            out,
            format!("{base}.direction"),
            d.device_type.map(|t| serde_json::json!(format!("{t:?}"))),
            Some(Unit::Identifier),
            "the platform did not establish whether this endpoint plays, captures or both",
        );
        push_opt(
            out,
            format!("{base}.state"),
            d.state
                .map(|s| serde_json::json!(format!("{s:?}").to_lowercase())),
            Some(Unit::Identifier),
            "the platform did not report an endpoint state for this device",
        );
        push_opt(
            out,
            format!("{base}.default"),
            d.is_default.map(|v| serde_json::json!(v)),
            None,
            concat!(
                "which endpoint the system routes to by default is a COM call ",
                "this crate does not make; it was previously whichever row the ",
                "enumeration returned first"
            ),
        );
        // Neither of these is read on any platform yet. The volume row already
        // said so; the mute row published a constant `false` as `measured`,
        // and the conformance suite caught it the moment the field could
        // express an absence.
        const NO_MIXER: &str =
            "IronMonitor has no mixer binding on this platform, so no level is read from this endpoint";
        push_opt(
            out,
            format!("{base}.volume"),
            d.volume.map(|v| serde_json::json!(v)),
            Some(Unit::Percent),
            NO_MIXER,
        );
        push_opt(
            out,
            format!("{base}.muted"),
            d.muted.map(|m| serde_json::json!(m)),
            None,
            NO_MIXER,
        );
    }
}

/// Cameras, and whether any of them is streaming.
fn resolve_cameras(out: &mut Vec<Reading>) {
    let monitor = match crate::camera::CameraMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            out.push(Reading::unavailable(
                "board.camera.<none>",
                None,
                format!("cameras could not be enumerated here: {e}"),
            ));
            return;
        }
    };

    let cameras = monitor.cameras();
    if cameras.is_empty() {
        out.push(Reading::unavailable(
            "board.camera.<none>",
            None,
            "camera enumeration succeeded and found no device",
        ));
        return;
    }

    for (i, c) in cameras.iter().enumerate() {
        let base = format!("board.camera.{i}");
        push_opt(
            out,
            format!("{base}.name"),
            c.name
                .as_deref()
                .filter(|n| !n.trim().is_empty())
                .map(|n| serde_json::json!(n)),
            Some(Unit::Text),
            "the platform gave this camera no name",
        );
        push_opt(
            out,
            format!("{base}.connection"),
            c.connection.map(|k| serde_json::json!(format!("{k:?}"))),
            Some(Unit::Identifier),
            "the platform did not establish how this camera is attached: macOS does not name the bus for a built-in camera, and Windows and Linux matched no known bus",
        );
        push_id(out, format!("{base}.driver"), &c.driver);
        // Zero pixels is not a frame size, so it is reported absent -- but the
        // reason used to say "this camera reports no supported mode list",
        // which is a claim about the device, and no reader on any platform has
        // ever asked it. The Linux path carries the comment "would need v4l2
        // ioctl", Windows and macOS fill zero without comment, and the
        // ontology attributed all three silences to the camera.
        const NO_MODE_LIST: &str = concat!(
            "no reader asks this camera for its mode list on any platform: the ",
            "Linux path would need the VIDIOC_ENUM_FRAMESIZES ioctl and the ",
            "Windows path the Media Foundation frame-size attribute, and ",
            "neither is implemented. This is ironmon not looking, not a camera ",
            "that answered with nothing"
        );
        push_opt(
            out,
            format!("{base}.max_width"),
            (c.max_width > 0).then(|| serde_json::json!(c.max_width)),
            Some(Unit::Count),
            NO_MODE_LIST,
        );
        push_opt(
            out,
            format!("{base}.max_height"),
            (c.max_height > 0).then(|| serde_json::json!(c.max_height)),
            Some(Unit::Count),
            NO_MODE_LIST,
        );
        push_opt(
            out,
            format!("{base}.active"),
            c.is_active.map(|a| serde_json::json!(a)),
            None,
            concat!(
                "whether this camera is streaming was not established: only ",
                "Linux probes the device node, and the Windows consent store ",
                "attributes use to an application rather than to a device"
            ),
        );
    }
}

/// How long the machine took to boot, when the platform measured it.
///
/// Bound late: the entity was declared and nothing resolved it, so it read "no
/// resolver bound on this build" — which was the wrong absence. The entity is
/// supported on Windows; what stops it here is privilege, and saying so is a
/// different fact than saying IronMonitor has not implemented it.
///
/// `BootMonitor` leaves `total` at `Duration::ZERO` when nothing was measured,
/// so zero is the sentinel and must not be published as a boot that took no
/// time. The reason given for the absence is platform-specific because the
/// reasons genuinely differ: Windows keeps the only real measurement in a log
/// that needs Administrator, while elsewhere it comes from `systemd-analyze`,
/// which is simply absent on a machine without systemd.
fn resolve_boot_duration(out: &mut Vec<Reading>) {
    // Only the timing: a full `BootMonitor` also enumerates the boot
    // configuration and startup items, none of which this entity uses.
    let boot_time = match crate::boot_config::BootMonitor::read_boot_time() {
        Ok(t) => t,
        Err(e) => {
            out.push(Reading::unavailable(
                "system.boot.duration",
                Some(Unit::Seconds),
                format!("the boot timing could not be read: {e}"),
            ));
            return;
        }
    };

    let secs = boot_time.total.as_secs_f64();
    if secs > 0.0 {
        out.push(Reading::measured(
            "system.boot.duration",
            serde_json::json!(secs),
            Some(Unit::Seconds),
        ));
        return;
    }

    #[cfg(target_os = "windows")]
    let reason = concat!(
        "Windows records a boot duration only in ",
        "Microsoft-Windows-Diagnostics-Performance/Operational event 100, which ",
        "is not readable without Administrator — this is a privilege ",
        "boundary, not a missing reader",
    );
    #[cfg(target_os = "linux")]
    let reason = concat!(
        "`systemd-analyze` reported no total, which is what a machine without ",
        "systemd or with an incomplete boot transaction looks like",
    );
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    let reason = "this platform publishes no boot duration IronMonitor knows how to read";

    out.push(Reading::unavailable(
        "system.boot.duration",
        Some(Unit::Seconds),
        reason,
    ));
}

/// Whether Secure Boot is enforcing, from the firmware flag.
///
/// The entity has been declared since the boot cluster was written and nothing
/// resolved it, so it fell to the unbound-id sweep and reported "no resolver
/// bound on this build" — on a machine where the flag is perfectly readable.
///
/// Two readers hold this and only one is honest. `boot_config` keeps it in a
/// `bool` and collapses a failed query with `unwrap_or(false)`, which reports
/// Secure Boot as *disabled* when it could not be read. `firmware` models it as
/// `SecureBootStatus`, which separates `Disabled` from `NotSupported` from
/// `Unknown`. That distinction is the whole reading, so `boot_config` is not
/// used here: off, unsupported and unread are three different answers and only
/// one of them is `false`.
fn resolve_secure_boot(out: &mut Vec<Reading>) {
    // Windows first, and unelevated. `firmware` asks `Confirm-SecureBootUEFI`,
    // which needs Administrator and so returns `Unknown` in normal use — this
    // machine reported "the firmware flag was not readable here" while the flag
    // sat in the registry the whole time. `SecureBoot\State\UEFISecureBootEnabled`
    // is readable without elevation and `secure_boot_enabled` already returns an
    // `Option`, so the absence survives.
    //
    // Same shape as the NVMe and ATA capabilities: both were scoped as needing
    // Administrator on a second reading and turned out not to. Check for an
    // unelevated source before accepting that a reading needs privilege.
    #[cfg(target_os = "windows")]
    {
        match crate::platform::windows::secure_boot_enabled() {
            Some(on) => {
                out.push(Reading::measured(
                    "system.boot.secure_boot",
                    serde_json::json!(on),
                    None,
                ));
            }
            None => {
                out.push(Reading::unavailable(
                    "system.boot.secure_boot",
                    None,
                    "the SecureBoot state key is absent, which is what a BIOS/CSM \
                     machine looks like — it is not the same as Secure Boot being \
                     turned off",
                ));
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        resolve_secure_boot_from_firmware(out);
    }
}

/// The non-Windows arm, split out so the `cfg` above stays readable.
#[cfg(not(target_os = "windows"))]
fn resolve_secure_boot_from_firmware(out: &mut Vec<Reading>) {
    use crate::firmware::SecureBootStatus;

    // Only the flag: the full inventory also runs `fwupdmgr`, which cost this
    // entity 25 s on a machine without a reachable fwupd daemon.
    let status = match crate::firmware::FirmwareInventory::read_secure_boot() {
        Ok(s) => s,
        Err(e) => {
            out.push(Reading::unavailable(
                "system.boot.secure_boot",
                None,
                format!("the firmware inventory could not be read: {e}"),
            ));
            return;
        }
    };

    match status {
        SecureBootStatus::Enabled => out.push(Reading::measured(
            "system.boot.secure_boot",
            serde_json::json!(true),
            None,
        )),
        SecureBootStatus::Disabled => out.push(Reading::measured(
            "system.boot.secure_boot",
            serde_json::json!(false),
            None,
        )),
        // Not the same as `false`. A firmware without Secure Boot cannot have it
        // turned off, and an agent auditing posture needs to tell "off" from
        // "unavailable on this hardware" before recommending anything.
        SecureBootStatus::NotSupported => out.push(Reading::unavailable(
            "system.boot.secure_boot",
            None,
            "this firmware does not implement Secure Boot, which is not the same \
             as having it disabled",
        )),
        SecureBootStatus::Unknown => out.push(Reading::unavailable(
            "system.boot.secure_boot",
            None,
            "the firmware flag was not readable here",
        )),
    }
}

/// Kernel parameters: what the platform reported, and none of what this crate
/// thinks about it.
///
/// The reader also computes `is_recommended`, `recommended`, `security_score`,
/// `network_score` and a list of free-text recommendations. Those are opinions
/// about what a value ought to be, and `ironmon tune`'s standing rule is that a
/// proposed value comes from what the system declared and never from this crate.
/// A score published beside a measured value borrows its authority, so the split
/// is here rather than a subset of the fields being passed through.
fn resolve_kernel_params(out: &mut Vec<Reading>) {
    let monitor = match crate::kernel_params::KernelParamsMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            out.push(Reading::unavailable(
                "system.kernel_param.<none>",
                None,
                format!("kernel parameters could not be read here: {e}"),
            ));
            return;
        }
    };

    let params = &monitor.report().params;
    if params.is_empty() {
        out.push(Reading::unavailable(
            "system.kernel_param.<none>",
            None,
            "no kernel parameter was readable here; on Windows the reader knows \
             one setting and reports nothing when the query returns empty",
        ));
        return;
    }

    for (i, p) in params.iter().enumerate() {
        let base = format!("system.kernel_param.{i}");
        push_id(out, format!("{base}.name"), &p.name);
        push_opt(
            out,
            format!("{base}.value"),
            p.value.as_ref().map(|v| serde_json::json!(v)),
            Some(Unit::Identifier),
            "the parameter was not readable here, so it has no value",
        );
        push_id(
            out,
            format!("{base}.category"),
            &format!("{:?}", p.category),
        );
    }
}

/// Services, as counts plus the names of the broken ones.
///
/// Deliberately not one entity per service. This machine runs 311, and
/// enumerating them would more than double every snapshot to carry a list no
/// consumer reads in full. The question being answered is "is anything broken,
/// and what" — so failures are named and the rest are counted.
fn resolve_services(out: &mut Vec<Reading>) {
    let monitor = match crate::services::ServiceMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            out.push(Reading::unavailable(
                "system.service.<none>",
                None,
                format!("the service manager could not be reached: {e}"),
            ));
            return;
        }
    };

    let services = monitor.services();
    if services.is_empty() {
        out.push(Reading::unavailable(
            "system.service.<none>",
            None,
            "the service manager was reached and reported no services, which on \
             a running machine means the enumeration is incomplete rather than \
             that nothing is installed",
        ));
        return;
    }

    let running = services.iter().filter(|s| s.is_active()).count();
    let failed: Vec<&str> = services
        .iter()
        .filter(|s| s.is_failed())
        .map(|s| s.name.as_str())
        .collect();

    for (id, n) in [
        ("system.service.count.total", services.len()),
        ("system.service.count.running", running),
        ("system.service.count.failed", failed.len()),
    ] {
        out.push(Reading::measured(
            id,
            serde_json::json!(n),
            Some(Unit::Count),
        ));
    }

    // Nothing is pushed when nothing has failed. The count above already says
    // zero, and a `<none>` here would claim the enumeration failed.
    for (i, name) in failed.iter().enumerate() {
        push_id(out, format!("system.service.failed.{i}"), name);
    }
}

/// Print queues the spooler knows about.
fn resolve_printers(out: &mut Vec<Reading>) {
    let monitor = match crate::printer::PrinterMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            out.push(Reading::unavailable(
                "system.printer.<none>",
                None,
                format!("printers could not be enumerated here: {e}"),
            ));
            return;
        }
    };

    let printers = monitor.printers();
    if printers.is_empty() {
        out.push(Reading::unavailable(
            "system.printer.<none>",
            None,
            "the spooler was reachable and holds no queue",
        ));
        return;
    }

    for (i, p) in printers.iter().enumerate() {
        let base = format!("system.printer.{i}");
        push_text(out, format!("{base}.name"), &p.name);
        push_text(out, format!("{base}.description"), &p.description);
        push_id(
            out,
            format!("{base}.connection"),
            &format!("{:?}", p.connection),
        );
        // `PrinterStatus::Unknown` renders as "unknown", which `push_id` turns
        // into an absence with a reason. That is the right outcome and it is
        // why the status goes through the guarded helper rather than being
        // pushed directly.
        push_id(out, format!("{base}.status"), &format!("{:?}", p.status));
        push_opt(
            out,
            format!("{base}.default"),
            p.is_default.map(|d| serde_json::json!(d)),
            None,
            "the default queue could not be read: `lpstat -d` did not succeed",
        );
        push_opt(
            out,
            format!("{base}.accepting_jobs"),
            p.accepting_jobs.map(|a| serde_json::json!(a)),
            None,
            concat!(
                "whether the queue takes new work is reported by CUPS and has ",
                "no equivalent in Win32_Printer; deriving it from the printer ",
                "status is the one thing this field exists not to do"
            ),
        );
        push_opt(
            out,
            format!("{base}.color"),
            p.color.map(|c| serde_json::json!(c)),
            None,
            concat!(
                "the spooler listed no capabilities for this printer, so whether ",
                "it prints in colour was not reported",
            ),
        );
    }
}

/// Bluetooth adapters. Deliberately not the devices they can see.
fn resolve_bluetooth(out: &mut Vec<Reading>) {
    let monitor = match crate::bluetooth::BluetoothMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            out.push(Reading::unavailable(
                "network.bluetooth.<none>",
                None,
                format!("Bluetooth adapters could not be enumerated here: {e}"),
            ));
            return;
        }
    };

    let adapters = monitor.adapters();
    if adapters.is_empty() {
        out.push(Reading::unavailable(
            "network.bluetooth.<none>",
            None,
            "Bluetooth enumeration succeeded and found no adapter",
        ));
        return;
    }

    for (i, a) in adapters.iter().enumerate() {
        let base = format!("network.bluetooth.{i}");
        push_opt(
            out,
            format!("{base}.name"),
            a.name.as_ref().map(|n| serde_json::json!(n)),
            Some(Unit::Text),
            "the platform reported no name for this adapter",
        );
        push_opt(
            out,
            format!("{base}.powered"),
            a.powered.map(|p| serde_json::json!(p)),
            None,
            "the platform's adapter record carries no radio power state",
        );
    }
}

/// What the processor says about itself, and which instructions it implements.
///
/// The reader's inferred performance scores are read and discarded here. They
/// are a table lookup keyed on the microarchitecture name, and publishing one
/// through an interface whose whole promise is that a value carries its own
/// provenance would be the clearest possible violation of that promise: there
/// is no provenance to give it. `Derived` would be a lie about the inputs and
/// `Measured` a lie about the method.
fn resolve_microarch(out: &mut Vec<Reading>) {
    let monitor = match crate::cpu_microarch::CpuMicroarchMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            out.push(Reading::unavailable(
                "cpu.microarch.<none>",
                None,
                format!("the processor could not be identified here: {e}"),
            ));
            return;
        }
    };

    push_microarch(out, monitor.report());
}

/// The microarchitecture readings for one report, separate from reading it so
/// a report with unread fields can be tested.
fn push_microarch(out: &mut Vec<Reading>, report: &crate::cpu_microarch::CpuMicroarchReport) {
    let uarch = &report.microarch;

    // Field by field. An earlier version pushed `{:?}` of the whole struct,
    // which put a Rust debug rendering -- braces, quotes, `None` -- into a
    // reading declared as an identifier. It parsed as a value and was one only
    // in the sense that a screenshot of a table is a table.
    push_spec_opt(
        out,
        "cpu.microarch.name",
        uarch.name.as_deref().map(|n| serde_json::json!(n)),
        Some(Unit::Identifier),
        "the processor was not identified as a known microarchitecture",
    );
    push_spec_id(out, "cpu.microarch.codename", &uarch.codename);
    push_spec_id(out, "cpu.microarch.vendor", &format!("{:?}", uarch.vendor));
    push_spec_id(out, "cpu.microarch.isa", &uarch.arch);
    push_spec_opt(
        out,
        "cpu.microarch.process",
        uarch.process_nm.map(|nm| serde_json::json!(nm)),
        Some(Unit::Count),
        "IronMonitor holds no process node for this microarchitecture",
    );
    push_spec_opt(
        out,
        "cpu.microarch.year",
        uarch.year.map(|y| serde_json::json!(y)),
        Some(Unit::Count),
        "IronMonitor holds no introduction date for this microarchitecture",
    );
    push_spec_opt(
        out,
        "cpu.microarch.hybrid",
        uarch.hybrid.map(|h| serde_json::json!(h)),
        None,
        "the processor was not identified, so whether it is a hybrid design is not known",
    );

    // Family zero identifies no x86 part that has ever shipped, so it means the
    // CPUID triple was not read rather than that this is family 0. When it is
    // missing the model and stepping beside it are missing too -- they are
    // decoded from the same leaf -- and stepping 0 is a legitimate value, so
    // publishing it while family is absent would present a default as a
    // reading. All three go together or none of them do.
    // `family > 0` was the proxy for "the triple was read", because the reader
    // returned zeros when it was not. The fields are `Option` now, so the
    // question is asked directly.
    let cpuid_read = report.family.is_some();
    for (suffix, value) in [
        ("family", report.family),
        ("model", report.model),
        ("stepping", report.stepping),
    ] {
        push_spec_opt(
            out,
            format!("cpu.microarch.{suffix}"),
            cpuid_read
                .then_some(value)
                .flatten()
                .map(|v| serde_json::json!(v)),
            Some(Unit::Count),
            "the CPUID family/model/stepping triple was not read on this platform",
        );
    }
    // ARM Linux kernels commonly omit the `cpu cores` line from /proc/cpuinfo.
    // When the readers filled these with `.unwrap_or(0)`, an unread count was
    // published as a specification of **zero cores**, and `smt_enabled` -- then
    // computed as `threads > cores && cores > 0` -- as a measurement that SMT
    // was off. The counts are `Option` now, and so is `smt_enabled`.
    for (suffix, value) in [
        ("physical_cores", report.physical_cores),
        ("logical_cores", report.logical_cores),
    ] {
        push_spec_opt(
            out,
            format!("cpu.microarch.{suffix}"),
            value.map(|v| serde_json::json!(v)),
            Some(Unit::Count),
            "the platform's processor description did not include this count",
        );
    }
    push_opt(
        out,
        "cpu.microarch.smt_enabled",
        report.smt_enabled.map(|smt| serde_json::json!(smt)),
        None,
        "SMT is judged by comparing logical to physical cores, and one of the two was not read",
    );

    // Present only. An extension the processor does not implement is not a
    // property of this machine, and listing it with a false flag invites a
    // consumer that forgets to read the flag to conclude the opposite. An
    // extension nobody checked is not absent either, so those are counted in
    // one unavailable row rather than dropped.
    let supported: Vec<_> = report
        .extensions
        .iter()
        .filter(|x| x.supported == Some(true))
        .collect();
    let unread = report
        .extensions
        .iter()
        .filter(|x| x.supported.is_none())
        .count();
    if unread > 0 {
        out.push(Reading::unavailable(
            "cpu.microarch.extension.<unread>",
            None,
            format!(
                "{unread} instruction set extensions were not checked: this platform \
                 offers neither CPUID for them nor a complete feature list, so their \
                 absence is unknown rather than established"
            ),
        ));
    }
    if supported.is_empty() {
        if unread == 0 {
            out.push(Reading::unavailable(
                "cpu.microarch.extension.<none>",
                None,
                "the processor was identified and reported no instruction set extensions, \
                 which means the extension probe failed rather than that the CPU has none",
            ));
        }
        return;
    }
    for (i, x) in supported.iter().enumerate() {
        let base = format!("cpu.microarch.extension.{i}");
        push_spec_id(out, format!("{base}.name"), &x.name);
        push_spec_id(
            out,
            format!("{base}.category"),
            &format!("{:?}", x.category),
        );
        push_spec_text(out, format!("{base}.description"), &x.description);
    }
}

/// Hardware cryptographic acceleration and random sources.
///
/// Both lists are filtered to what is actually present, and both carry their own
/// `<none>` row. A machine with no hardware RNG is a real state an agent may
/// need to act on -- it changes how a key should be generated -- and it must not
/// be reachable by the same silence as a reader that failed.
fn resolve_crypto(out: &mut Vec<Reading>) {
    let monitor = match crate::crypto_accel::CryptoAccelMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            out.push(Reading::unavailable(
                "cpu.crypto.<none>",
                None,
                format!("hardware crypto support could not be determined here: {e}"),
            ));
            return;
        }
    };

    let report = monitor.report();

    let accelerated: Vec<_> = report
        .features
        .iter()
        .filter(|f| f.hardware_accelerated)
        .collect();
    if accelerated.is_empty() {
        out.push(Reading::unavailable(
            "cpu.crypto.<none>",
            None,
            "the processor reports no hardware-accelerated cryptographic primitive",
        ));
    }
    for (i, f) in accelerated.iter().enumerate() {
        let base = format!("cpu.crypto.feature.{i}");
        push_spec_id(out, format!("{base}.name"), &f.name);
        push_spec_id(out, format!("{base}.flag"), &f.cpu_flag);
        push_spec_id(
            out,
            format!("{base}.category"),
            &format!("{:?}", f.category),
        );
        // Always unavailable. This row used to publish a per-primitive constant
        // (AES 10 GB/s and so on) as `Derived`, and a constant written down
        // from a rule of thumb is not a throughput of this processor. Nothing
        // here benchmarks, so the row stays declared and says why it is empty.
        out.push(Reading::unavailable(
            format!("{base}.throughput"),
            Some(Unit::BytesPerSecond),
            "no throughput is measured; the figure was a per-primitive constant",
        ));
    }

    let sources: Vec<_> = report.rng_sources.iter().filter(|r| r.available).collect();
    if sources.is_empty() {
        // Two very different situations reach here, and saying "this machine
        // has no hardware RNG" would be wrong in one of them. On Windows the
        // feature list above routinely carries RDRAND and RDSEED while
        // `rng_sources` comes back empty, because the two are filled by
        // different probes and only one of them is implemented there. Asserting
        // the machine has no random source while IronMonitor has just reported the
        // instruction that provides one is a contradiction an agent would be
        // right to act on and wrong to believe.
        let instruction_present = accelerated.iter().any(|f| {
            matches!(
                f.category,
                crate::crypto_accel::CryptoCategory::RandomNumberGen
            )
        });
        out.push(Reading::unavailable(
            "cpu.crypto.rng.<none>",
            None,
            if instruction_present {
                "the hardware random source probe enumerated nothing, but the feature \
                 list above reports a random number instruction - this is a gap in the \
                 probe on this platform rather than a machine without an RNG"
            } else {
                "no hardware random source was found, and no random number instruction \
                 was reported either"
            },
        ));
        return;
    }
    for (i, r) in sources.iter().enumerate() {
        let base = format!("cpu.crypto.rng.{i}");
        push_spec_id(out, format!("{base}.name"), &r.name);
        push_spec_id(
            out,
            format!("{base}.source"),
            &format!("{:?}", r.source_type),
        );
        push_spec_opt(
            out,
            format!("{base}.quality"),
            r.quality.map(|q| serde_json::json!(q)),
            Some(Unit::Count),
            "this source declares no entropy figure, and assuming one would be worse \
             than saying nothing",
        );
    }
}

/// The two channel counts. Each is published as read, or unavailable with the
/// reason it is not. The maximum is never read on any platform, so it is always
/// unavailable; the module count it used to be taken from is not a limit.
fn push_channel_counts(out: &mut Vec<Reading>, channels: &crate::memory_bandwidth::ChannelConfig) {
    push_spec_opt(
        out,
        "memory.bandwidth.channels",
        channels.active_channels.map(|c| serde_json::json!(c)),
        Some(Unit::Count),
        "no DIMM locator names a channel, and a module count does not establish one",
    );
    push_spec_opt(
        out,
        "memory.bandwidth.max_channels",
        channels.max_channels.map(|c| serde_json::json!(c)),
        Some(Unit::Count),
        "no platform reader establishes the controller's channel limit",
    );
}

/// Memory bandwidth, every figure of which is arithmetic.
///
/// The estimate is worth publishing and worth labelling. `Derived` is not a
/// weaker `Measured`; it is a different claim, and the difference is the whole
/// reason an agent can use these numbers safely. Nothing here was benchmarked.
fn resolve_memory_bandwidth(out: &mut Vec<Reading>) {
    let monitor = match crate::memory_bandwidth::MemoryBandwidthMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            // The cluster's entities inherit this reason in `snapshot`'s
            // catch-all, rather than being told no resolver is bound.
            out.push(Reading::unavailable(
                "memory.bandwidth.<none>",
                None,
                format!(
                    "the memory configuration needed for an estimate is not readable here: {e}"
                ),
            ));
            return;
        }
    };

    let est = monitor.estimate();

    push_spec_id(
        out,
        "memory.bandwidth.generation",
        &format!("{:?}", est.generation),
    );

    // The channel counts are published on every path below. Each is either
    // read or unavailable with its reason, and neither is ever inferred from
    // the module count.
    push_channel_counts(out, &est.channels);

    // Everything below rests on the generation, and an unidentified generation
    // does not stop the estimator producing numbers -- it falls back to 3200
    // MT/s, a 64-bit bus and a 0.75 efficiency factor, none of which is a fact
    // about this machine. A VM's SMBIOS routinely names no generation, so on
    // those the whole chain was publishing defaults as `Specification` and
    // `Derived` readings with nothing to distinguish them from figures that had
    // been read. Withholding the chain is the only honest answer: the inputs
    // were not read, so the outputs are not estimates of anything.
    let unidentified = est.generation == crate::memory_bandwidth::MemoryGeneration::Unknown;
    const NO_GENERATION: &str = "the memory generation was not identified, so the transfer \
                                 rate and every bandwidth figure below it would be a built-in \
                                 default rather than a property of this machine";

    if unidentified {
        for id in [
            "memory.bandwidth.speed",
            "memory.bandwidth.peak",
            "memory.bandwidth.achievable",
            "memory.bandwidth.stream_triad",
        ] {
            let unit = if id == "memory.bandwidth.speed" {
                Unit::Count
            } else {
                Unit::BytesPerSecond
            };
            out.push(Reading::unavailable(id, Some(unit), NO_GENERATION));
        }
        return;
    }

    // The generation is known but the speed may not be. That case used to be
    // filled from a per-generation lookup table and published here as a
    // `specification` of this machine -- the guard above covered an unknown
    // generation and not an unknown speed, which fell back to the same kind of
    // default. Everything derived from the speed is withheld with it.
    let Some(speed) = est.speed_mts else {
        const NO_SPEED: &str = concat!(
            "no DIMM reported a transfer rate, so the speed and every bandwidth ",
            "figure derived from it would be a built-in default"
        );
        out.push(Reading::unavailable(
            "memory.bandwidth.speed",
            Some(Unit::Count),
            NO_SPEED,
        ));
        for id in [
            "memory.bandwidth.peak",
            "memory.bandwidth.achievable",
            "memory.bandwidth.stream_triad",
        ] {
            out.push(Reading::unavailable(
                id,
                Some(Unit::BytesPerSecond),
                NO_SPEED,
            ));
        }
        return;
    };

    out.push(Reading::spec(
        "memory.bandwidth.speed",
        serde_json::json!(speed),
        Some(Unit::Count),
    ));

    // Achievable and STREAM Triad used to be the peak times a fixed factor. No
    // factor is read from this machine or published as a specification, and no
    // benchmark is run, so neither is published as a value, whether or not the
    // peak could be computed.
    const NO_EFFICIENCY: &str = concat!(
        "no efficiency figure is read from this machine and no benchmark is run; ",
        "the achievable and STREAM Triad figures used to be the peak times a fixed ",
        "per-generation factor, which is a rule of thumb rather than a measurement"
    );

    // The peak is built on the active channel count. Without it the peak would
    // be the speed times a guessed number of channels.
    let Some(peak) = est.peak_bandwidth_gbs else {
        const NO_CHANNELS: &str = concat!(
            "the active channel count was not read from DIMM locators, so every ",
            "bandwidth figure derived from it would be a guess at the channel count"
        );
        out.push(Reading::unavailable(
            "memory.bandwidth.peak",
            Some(Unit::BytesPerSecond),
            NO_CHANNELS,
        ));
        for id in [
            "memory.bandwidth.achievable",
            "memory.bandwidth.stream_triad",
        ] {
            out.push(Reading::unavailable(
                id,
                Some(Unit::BytesPerSecond),
                NO_EFFICIENCY,
            ));
        }
        return;
    };

    // GB/s to bytes per second, which is the unit the entities declare. Decimal
    // gigabytes, not gibibytes: memory bandwidth is quoted in the same decimal
    // units as the transfer rate it is computed from, and converting with 1024
    // would inflate every figure by 7%.
    const GB: f64 = 1_000_000_000.0;
    out.push(Reading::derived(
        "memory.bandwidth.peak",
        serde_json::json!(peak * GB),
        Some(Unit::BytesPerSecond),
    ));

    for id in [
        "memory.bandwidth.achievable",
        "memory.bandwidth.stream_triad",
    ] {
        out.push(Reading::unavailable(
            id,
            Some(Unit::BytesPerSecond),
            NO_EFFICIENCY,
        ));
    }
}

/// `push_opt` for firmware-declared values: same absence handling, but the
/// present case carries `Specification` rather than `Measured`. Without this a
/// DIMM's part number would claim to have been measured off the module.
pub(super) fn push_spec_opt(
    out: &mut Vec<Reading>,
    id: impl Into<String>,
    value: Option<serde_json::Value>,
    unit: Option<Unit>,
    why_absent: &str,
) {
    match value {
        Some(v) if v.as_str().is_some_and(names_an_absence) => {
            out.push(Reading::unavailable(
                id,
                unit,
                format!("reader returned {v}, which names an absence rather than a value"),
            ));
        }
        Some(v) => out.push(Reading::spec(id, v, unit)),
        None => out.push(Reading::unavailable(id, unit, why_absent)),
    }
}

/// Package energy domains, where the platform exposes them.
///
/// The absence path is written first and deliberately: on Windows and macOS
/// there is no unprivileged RAPL interface at all, and the failure has to arrive
/// as a stated reason rather than as an empty list. The reader returned
/// `Ok(vec![])` on both until this was wired, which is indistinguishable from a
/// Linux box whose zones are all disabled.
fn resolve_rapl(out: &mut Vec<Reading>) {
    let mut monitor = match crate::rapl::RaplMonitor::new() {
        Ok(m) => m,
        Err(e) => {
            out.push(Reading::unavailable(
                "power.rapl.<none>",
                None,
                format!("RAPL is not readable here: {e}"),
            ));
            return;
        }
    };

    if let Err(e) = monitor.refresh() {
        out.push(Reading::unavailable(
            "power.rapl.<none>",
            None,
            format!("RAPL is not readable here: {e}"),
        ));
        return;
    }

    let readings = monitor.readings();

    if readings.is_empty() {
        // Reached only where the interface exists and enumerated nothing, which
        // is a different fact from the platform not having one.
        out.push(Reading::unavailable(
            "power.rapl.<none>",
            None,
            "the RAPL interface is present and enumerated no energy domains",
        ));
        return;
    }

    for (i, r) in readings.iter().enumerate() {
        let base = format!("power.rapl.{i}");
        push_text(out, format!("{base}.name"), &r.name);
        out.push(Reading::measured(
            format!("{base}.energy"),
            serde_json::json!(r.energy_uj),
            Some(Unit::Count),
        ));
        // `push_opt`, not `Reading::measured`: the range was `u64::MAX` when
        // unread and was published here as a measurement of it.
        push_opt(
            out,
            format!("{base}.max_energy_range"),
            r.max_energy_range_uj.map(|v| serde_json::json!(v)),
            Some(Unit::Count),
            "the domain's max_energy_range_uj attribute could not be read",
        );
        push_opt(
            out,
            format!("{base}.power_limit"),
            // Microwatts to watts, which is the unit the entity declares.
            r.power_limit_uw
                .map(|uw| serde_json::json!(uw as f64 / 1_000_000.0)),
            Some(Unit::Watts),
            "this RAPL domain publishes no power constraint",
        );
        // `push_opt`, not `Reading::measured`: `enabled` used to default to `true`
        // when its attribute was unreadable, and was published as a measurement.
        push_opt(
            out,
            format!("{base}.enabled"),
            r.enabled.map(|e| serde_json::json!(e)),
            None,
            "the domain's enabled attribute could not be read",
        );
    }
}

fn resolve_power(out: &mut Vec<Reading>) {
    match crate::battery::BatteryMonitor::new() {
        Ok(monitor) => {
            let batteries = monitor.batteries();
            if batteries.is_empty() {
                out.push(Reading::unavailable(
                    "power.battery.percentage",
                    Some(Unit::Percent),
                    "no battery present (desktop or always-AC machine)",
                ));
            } else {
                push_opt(
                    out,
                    "power.battery.percentage".to_string(),
                    batteries[0].charge_percent.map(|p| serde_json::json!(p)),
                    Some(Unit::Percent),
                    "a battery is present but its charge gauge could not be read",
                );
            }
        }
        Err(e) => out.push(Reading::unavailable(
            "power.battery.percentage",
            Some(Unit::Percent),
            format!("battery monitor unavailable: {e}"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A backend that failed is a row of its own, with every reason it gave, and
    /// no value. Two failures from one backend share a row rather than colliding.
    #[test]
    fn a_failed_gpu_backend_is_an_unavailable_row_with_its_reasons() {
        let failures = vec![
            ("amd", "0000:03:00.0: ROCm: no HIP runtime".to_string()),
            ("nvidia", "NVML: driver not loaded".to_string()),
            ("amd", "0000:04:00.0: sysfs: permission denied".to_string()),
        ];
        let mut out = Vec::new();
        push_backend_failures(&mut out, &failures);

        assert_eq!(out.len(), 2, "one row per failing backend: {out:?}");
        let amd = out
            .iter()
            .find(|r| r.id == "gpu.backend.amd.<unreadable>")
            .expect("amd row");
        assert_eq!(amd.provenance, Provenance::Unavailable);
        assert!(amd.value.is_none());
        let note = amd.note.as_deref().expect("a reason");
        assert!(note.contains("no HIP runtime"), "{note}");
        assert!(note.contains("permission denied"), "{note}");
        let nvidia = out
            .iter()
            .find(|r| r.id == "gpu.backend.nvidia.<unreadable>")
            .expect("nvidia row");
        assert!(nvidia
            .note
            .as_deref()
            .unwrap()
            .contains("driver not loaded"));
    }

    /// When every backend failed, each one gets its own row with its reason, beside
    /// the aggregate `gpu.<unreadable>` row. No GPU row is produced, and no value.
    #[test]
    fn an_all_failed_gpu_enumeration_reports_each_backend() {
        let err = crate::IronError::GpuDetectionFailed(vec![
            ("nvidia", "NVML: driver not loaded".to_string()),
            ("amd", "0000:03:00.0: ROCm: no HIP runtime".to_string()),
        ]);
        let mut out = Vec::new();
        push_gpu_enumeration_failure(&mut out, &err);

        let ids: Vec<&str> = out.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids.len(), 3, "{ids:?}");
        for id in [
            "gpu.<unreadable>",
            "gpu.backend.nvidia.<unreadable>",
            "gpu.backend.amd.<unreadable>",
        ] {
            assert!(ids.contains(&id), "missing {id}: {ids:?}");
        }
        for r in &out {
            assert_eq!(r.provenance, Provenance::Unavailable, "{}", r.id);
            assert!(r.value.is_none(), "{}", r.id);
        }
        let nvidia = out
            .iter()
            .find(|r| r.id == "gpu.backend.nvidia.<unreadable>")
            .expect("nvidia row");
        assert!(nvidia
            .note
            .as_deref()
            .unwrap()
            .contains("driver not loaded"));
        let aggregate = out
            .iter()
            .find(|r| r.id == "gpu.<unreadable>")
            .expect("aggregate row");
        assert!(aggregate
            .note
            .as_deref()
            .unwrap()
            .contains("ROCm: no HIP runtime"));
    }

    /// An enumeration failure that carries no per-backend detail keeps the single
    /// aggregate row and adds no backend rows.
    #[test]
    fn an_unstructured_gpu_enumeration_failure_has_no_backend_rows() {
        let err = crate::IronError::Other("boom".to_string());
        let mut out = Vec::new();
        push_gpu_enumeration_failure(&mut out, &err);

        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0].id, "gpu.<unreadable>");
    }

    /// The invariant the whole module exists for: a missing value is never a zero,
    /// and never silent about why.
    /// Zero is how the microarch readers say a core count was not read, and
    /// it was published as a specification of zero cores -- with SMT
    /// "measured" off, since that is computed from the two counts.
    #[test]
    fn unread_core_counts_are_not_zero_cores_and_do_not_decide_smt() {
        use crate::cpu_microarch::{CpuMicroarchMonitor, CpuVendor};
        let mut report = CpuMicroarchMonitor::default().report().clone();
        report.microarch.vendor = CpuVendor::Unknown;
        report.physical_cores = None;
        report.logical_cores = Some(16);
        report.smt_enabled = None;

        let mut out = Vec::new();
        push_microarch(&mut out, &report);
        let get = |id: &str| out.iter().find(|r| r.id == id).cloned().expect(id);

        let physical = get("cpu.microarch.physical_cores");
        assert_eq!(physical.provenance, Provenance::Unavailable);
        assert!(physical.value.is_none());
        let logical = get("cpu.microarch.logical_cores");
        assert_eq!(logical.value, Some(serde_json::json!(16)));
        let smt = get("cpu.microarch.smt_enabled");
        assert_eq!(
            smt.provenance,
            Provenance::Unavailable,
            "SMT was decided from an unread count"
        );
    }

    #[test]
    fn unavailable_readings_carry_no_value_and_state_a_reason() {
        for r in snapshot() {
            if r.provenance == Provenance::Unavailable {
                assert!(
                    r.value.is_none(),
                    "{} is unavailable but carries a value: {:?}",
                    r.id,
                    r.value
                );
                assert!(
                    r.note.as_ref().is_some_and(|n| !n.trim().is_empty()),
                    "{} is unavailable with no reason given",
                    r.id
                );
            } else {
                assert!(
                    r.value.is_some(),
                    "{} claims provenance {:?} but has no value",
                    r.id,
                    r.provenance
                );
            }
        }
    }

    #[test]
    fn only_measured_readings_count_as_observations() {
        for r in snapshot() {
            let expected = r.provenance == Provenance::Measured && r.value.is_some();
            assert_eq!(r.is_observation(), expected, "{}", r.id);
        }
    }

    /// Every resolved id must be one the ontology names — otherwise the schema an
    /// agent fetched does not describe what it receives.
    #[test]
    fn every_reading_maps_to_a_declared_entity() {
        let ontology = Ontology::build();
        for r in snapshot() {
            assert!(
                lookup_template(&ontology, &r.id).is_some(),
                "{} was resolved but is not declared in the ontology",
                r.id
            );
            assert!(
                !Ontology::is_template(&r.id),
                "{} is a template, not a concrete reading",
                r.id
            );
        }
    }

    /// Live values must satisfy the ranges the ontology declares.
    ///
    /// This held at rest and failed under the load of the full test suite, when a
    /// per-core utilization derived as `user + system` drifted past 100 percent.
    /// Two things changed: the derivation now uses `100 - idle`, and `snapshot`
    /// withholds anything the ontology rejects. The assertion is therefore now
    /// structural rather than a matter of timing.
    #[test]
    fn live_readings_are_physically_possible() {
        let problems = validate(&snapshot());
        assert!(problems.is_empty(), "impossible readings: {problems:#?}");
    }

    /// The gate must withhold rather than clamp. A clamped value looks like a
    /// reading and is not one, which is the failure mode this module exists to
    /// prevent — and it would destroy the evidence that sampling went wrong.
    #[test]
    fn out_of_range_values_are_withheld_with_the_offending_value_named() {
        use crate::ontology::{Domain, EntityKind};

        let ontology = Ontology::build();
        let entity = ontology.get("cpu.total.utilization").unwrap();
        assert_eq!(entity.domain, Domain::Cpu);
        assert_eq!(entity.kind, EntityKind::Measurement);

        // The range check the gate relies on, exercised directly: an impossible
        // percentage must be reported as a problem, not silently corrected.
        let problem = entity
            .validate_range(103.0)
            .expect("103 percent should be rejected");
        assert!(
            problem.contains("103"),
            "the rejection must name the offending value so it can be diagnosed, \
             got: {problem}"
        );
        assert!(entity.validate_range(99.9).is_none());
    }

    /// An id an agent cannot type is not an id.
    ///
    /// Device names come from vendors, not from ironmon: the first version of the
    /// network resolver emitted `network.Bluetooth Network Connection.rx_bytes`,
    /// which cannot be passed to `ironmon get` without quoting and whose spaces make
    /// the dotted structure ambiguous. Segments are sanitised at construction; this
    /// asserts the whole snapshot honours it.
    #[test]
    fn every_id_is_shell_safe_and_well_structured() {
        for r in snapshot() {
            assert!(
                !r.id.contains(char::is_whitespace),
                "{} contains whitespace, so it cannot be passed as a bare argument",
                r.id
            );
            assert!(
                !r.id.contains("..") && !r.id.starts_with('.') && !r.id.ends_with('.'),
                "malformed id: {}",
                r.id
            );
            for segment in r.id.split('.') {
                assert!(!segment.is_empty(), "{} has an empty path segment", r.id);
            }
        }
    }

    #[test]
    fn id_segments_are_sanitised_without_collapsing_distinct_names() {
        assert_eq!(
            id_segment("Bluetooth Network Connection"),
            "Bluetooth_Network_Connection"
        );
        assert_eq!(id_segment("eth0.100"), "eth0_100");
        assert_eq!(id_segment("  spaced  "), "spaced");
        // A name made entirely of separators still has to yield a usable segment.
        assert_eq!(id_segment("///"), "unnamed");
        // Distinct names must not collide into one id.
        assert_ne!(id_segment("eth0"), id_segment("eth1"));
    }

    /// A diagnostic must only appear when its condition holds. `disk.<none>` in a
    /// snapshot that also lists eight disk readings is a contradiction, and one that
    /// would teach an agent to distrust the diagnostics generally.
    #[test]
    fn diagnostics_do_not_contradict_the_readings_beside_them() {
        let readings = snapshot();
        for domain in crate::ontology::Domain::ALL {
            let none_id = format!("{}.<none>", domain.as_str());
            let has_none = readings.iter().any(|r| r.id == none_id);
            if !has_none {
                continue;
            }
            // Only rows carrying an actual observation can contradict the
            // diagnostic. An unavailable row asserts nothing about the hardware:
            // `gpu.setting.perf_level` reported as "no resolver bound on this
            // build" sits perfectly happily beside `gpu.<none>`, because neither
            // claims a GPU is present. Counting those made the test fire on a
            // Linux runner with no GPU, where three writable GPU settings are
            // declared from their registered apply handlers and read by nothing.
            //
            // The doc above always said "eight disk readings" — readings, values.
            // The predicate simply did not say it.
            let real_rows: Vec<&str> = readings
                .iter()
                .filter(|r| {
                    r.id.starts_with(&format!("{}.", domain.as_str()))
                        && !r.id.contains('<')
                        && r.is_observation()
                })
                .map(|r| r.id.as_str())
                .collect();
            // The ids, not just how many. A count says a contradiction exists and
            // leaves you to guess which resolver caused it; on a platform you
            // cannot reproduce locally that guess is the whole cost of the fix.
            assert!(
                real_rows.is_empty(),
                "{none_id} claims the domain enumerated nothing, but these {} rows are present alongside it: {real_rows:?}",
                real_rows.len(),
            );
        }
    }

    /// Every domain the ontology declares must appear in a snapshot, even when the
    /// machine has no such device. Silence would leave an agent unable to tell "no
    /// disks here" from "IronMonitor does not read disks".
    #[test]
    fn no_declared_domain_is_silently_absent() {
        let readings = snapshot();
        for domain in crate::ontology::Domain::ALL {
            let prefix = format!("{}.", domain.as_str());
            assert!(
                readings.iter().any(|r| r.id.starts_with(&prefix)),
                "domain {} produced no rows at all — an agent cannot distinguish an \
                 absent device from an unimplemented reader",
                domain.as_str()
            );
        }
    }

    #[test]
    fn ids_are_unique_within_a_snapshot() {
        let readings = snapshot();
        let mut seen = std::collections::HashSet::new();
        for r in &readings {
            assert!(seen.insert(r.id.clone()), "duplicate reading id: {}", r.id);
        }
    }

    #[test]
    fn get_rejects_templates_and_finds_concrete_ids() {
        assert!(
            get("gpu.{n}.name").is_none(),
            "a template is not a question with an answer"
        );
        // memory.total resolves on every supported platform; on an unsupported one
        // it is still present, as an unavailable reading.
        assert!(get("memory.total").is_some());
        assert!(get("no.such.entity").is_none());
    }

    #[test]
    fn coverage_accounts_for_every_reading() {
        // One snapshot, tallied. The previous version compared `coverage()`
        // against a second, independent `snapshot()` and asserted equal lengths —
        // which is a race on a live machine, since a USB device or a process can
        // come and go between the two calls. It passed for as long as the suite
        // was quiet enough, then failed under parallel load for no reason
        // connected to what it was testing.
        let readings = snapshot();
        let c = coverage_of(&readings);
        assert_eq!(c.total, c.resolved + c.unavailable);
        assert_eq!(c.total, readings.len());
    }
}

#[cfg(test)]
mod inference_resolve_tests {
    use super::*;

    #[test]
    fn unreachable_engine_is_a_named_absence_not_an_idle_engine() {
        // Take a port, free it, and point the resolver at it: the connection is refused.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .expect("bind")
            .local_addr()
            .expect("addr")
            .port();
        let mut out = Vec::new();
        resolve_ironworks(&mut out, &format!("http://127.0.0.1:{port}"));
        let none = out
            .iter()
            .find(|r| r.id == "inference.ironworks.<none>")
            .expect("the absence row");
        assert_eq!(none.provenance, Provenance::Unavailable);
        assert!(none.value.is_none());
        let note = none.note.as_deref().unwrap_or("");
        assert!(
            note.starts_with(&format!(
                "no IronWorks engine answered at http://127.0.0.1:{port}/metrics:"
            )),
            "{note}"
        );
        assert_eq!(out.len(), 1, "only the absence row is emitted: {out:?}");
    }

    /// A read that stopped before its first file must not report that there are none.
    #[test]
    fn a_truncated_scan_does_not_claim_there_are_no_recordings() {
        let mut scan = crate::agents::Scan::empty(std::path::Path::new("recordings"));
        assert!(claims_no_recordings(&scan));
        scan.dir_exists = true;
        assert!(claims_no_recordings(&scan));
        scan.files_truncated = 11_213;
        assert!(!claims_no_recordings(&scan));
    }

    /// A process that never runs the gpu readers still gets identifiers to match against:
    /// an unfilled cache is loaded once, a failed load is retried, and a published set wins.
    #[test]
    fn an_unfilled_gpu_identity_cache_is_loaded_once() {
        let cache = GpuIdentityCache::new(None);
        assert!(identity_or_load(&cache, || None).is_empty());
        let gpu = monitor_gpu(0, Some("0000:01:00.0".into()), None).unwrap();
        let loaded = identity_or_load(&cache, || Some(vec![gpu.clone()]));
        assert_eq!(
            loaded,
            vec![gpu.clone()],
            "a failed load must not be cached"
        );
        let again = identity_or_load(&cache, || panic!("a filled cache must not reload"));
        assert_eq!(again, vec![gpu]);
        assert!(monitor_gpu(0, None, None).is_none());
    }

    /// The gpu readers publish their identifiers and inference reads them back by their
    /// merged index, so an engine's GPU can be matched to the right `gpu.{n}` without the
    /// gpu readers running in the inference pass.
    #[test]
    fn gpu_identity_cache_round_trips_and_matches() {
        use crate::inference::ironworks::{match_gpu, GpuMemory, MonitorGpu};
        let published = vec![
            MonitorGpu {
                index: 0,
                pci_bus_id: Some("0000:01:00.0".into()),
                uuid: Some("GPU-aaa".into()),
            },
            MonitorGpu {
                index: 1,
                pci_bus_id: Some("0000:02:00.0".into()),
                uuid: Some("GPU-bbb".into()),
            },
        ];
        publish_gpu_identity(published.clone());
        let read_back = cached_gpu_identity();
        assert_eq!(
            read_back, published,
            "the cache round-trips the identifiers"
        );

        // An engine reporting the second card's PCI address matches gpu.{1}, not its own
        // device index.
        let engine = GpuMemory {
            device_index: Some(0),
            pci_bus_id: Some("0000:02:00.0".into()),
            uuid: None,
            engine_vram_used_bytes: None,
        };
        assert_eq!(match_gpu(&engine, &read_back), Ok(1));
    }
}

#[cfg(test)]
mod inference_resolver_tests {
    use super::*;
    use crate::inference::poller_tests::{Stub, A_BODY, METRICS_OFF_BODY};

    fn reading<'a>(out: &'a [Reading], id: &str) -> Option<&'a Reading> {
        out.iter().find(|r| r.id == id)
    }

    /// The engine runs with `--metrics` off: its 404 reply is named as that state,
    /// not as an engine that did not answer.
    #[test]
    fn a_metrics_off_engine_is_named_apart_from_no_engine() {
        let stub = Stub::start(404, METRICS_OFF_BODY);
        let mut out = Vec::new();
        resolve_ironworks(&mut out, &stub.url());
        stub.stop();
        let none = reading(&out, "inference.ironworks.<none>").expect("the state is reported");
        assert_eq!(none.provenance, Provenance::Unavailable);
        let note = none.note.as_deref().unwrap_or_default();
        assert!(
            note.starts_with("engine running, metrics not enabled — start it with --metrics"),
            "{note}"
        );
        assert!(!note.contains("no engine answered"), "{note}");
    }

    /// Nothing listening: the other state, with the endpoint and the cause.
    #[test]
    fn an_absent_engine_says_no_engine_answered_with_the_endpoint() {
        // Bind and drop a listener, so the port is known to be closed.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .expect("bind")
            .local_addr()
            .expect("addr")
            .port();
        let base = format!("http://127.0.0.1:{port}");
        let mut out = Vec::new();
        resolve_ironworks(&mut out, &base);
        let none = reading(&out, "inference.ironworks.<none>").expect("the state is reported");
        let note = none.note.as_deref().unwrap_or_default();
        assert!(
            note.starts_with("no IronWorks engine answered at http://127.0.0.1:"),
            "{note}"
        );
        assert!(!note.contains("metrics not enabled"), "{note}");
    }

    /// A 404 that is not the metrics-off body is not claimed as that state.
    #[test]
    fn a_404_with_another_body_is_not_claimed_as_metrics_off() {
        let stub = Stub::start(404, "<html>nope</html>");
        let mut out = Vec::new();
        resolve_ironworks(&mut out, &stub.url());
        stub.stop();
        let note = reading(&out, "inference.ironworks.<none>")
            .and_then(|r| r.note.clone())
            .unwrap_or_default();
        assert!(!note.contains("metrics not enabled"), "{note}");
        assert!(note.contains("HTTP 404"), "{note}");
    }

    /// A good body: configured tiers report their counters and value, the ratio
    /// and rates say why they have no value, and prefetch is declared present.
    #[test]
    fn a_good_body_reports_counters_and_marks_rates_as_needing_two_samples() {
        let stub = Stub::start(200, A_BODY);
        let mut out = Vec::new();
        resolve_ironworks(&mut out, &stub.url());
        stub.stop();
        let hits = reading(&out, "inference.ironworks.tier.vram.hits_total")
            .expect("the VRAM hit counter is reported");
        assert_eq!(hits.value, Some(serde_json::json!(1840221)));
        assert_eq!(hits.provenance, Provenance::Measured);
        let rate = reading(&out, "inference.ironworks.decode.completion_tok_s")
            .expect("the rate is reported");
        assert_eq!(rate.provenance, Provenance::Unavailable);
        assert!(rate
            .note
            .as_deref()
            .unwrap_or_default()
            .contains("two samples"));
        let ratio = reading(&out, "inference.ironworks.tier.vram.hit_ratio")
            .expect("the ratio is reported");
        assert_eq!(ratio.provenance, Provenance::Unavailable);
        assert!(reading(&out, "inference.ironworks.tier.prefetch.requested_total").is_some());
        assert!(reading(&out, "inference.ironworks.tier.nvme.latency_p50_ms").is_some());
    }
}

#[cfg(test)]
mod scoped_get_tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    fn scope_of(segments: &[&str]) -> Scope {
        Scope::of(
            segments
                .iter()
                .map(|s| s.to_string())
                .collect::<BTreeSet<_>>(),
        )
    }

    /// An empty scope runs no reader, so it produces no hardware row at all. This is
    /// what keeps an unknown or mistyped id from touching hardware.
    #[test]
    fn an_empty_scope_runs_no_reader() {
        let ontology = Ontology::build();
        let rows = pipeline(&ontology, &scope_of(&[]));
        assert!(rows.is_empty(), "an empty scope produced {rows:?}");
    }

    /// Unknown ids and templates are refused by the schema, before any pass starts.
    #[test]
    fn unknown_and_template_ids_resolve_to_nothing() {
        assert!(get("definitely.not.an.entity").is_none());
        assert!(get("gpu.{n}.name").is_none());
    }

    /// A derived entity needs every domain its declared inputs are in.
    #[test]
    fn derived_entities_need_the_segments_of_their_inputs() {
        let ontology = Ontology::build();
        let derived: Vec<&Entity> = ontology
            .entities
            .values()
            .filter(|e| !e.derived_from.is_empty())
            .collect();
        assert!(!derived.is_empty(), "no derived entities to check");
        for entity in derived {
            let needed = needed_segments(&ontology, &entity.id, entity);
            for input in &entity.derived_from {
                assert!(
                    needed.contains(first_segment(input)),
                    "{} is derived from {input}, but a get would not run the {} readers",
                    entity.id,
                    first_segment(input)
                );
            }
        }
    }

    /// An inference engine's GPUs are matched against cached identifiers, so an inference
    /// id does not need the GPU readers.
    #[test]
    fn inference_ids_do_not_need_the_gpu_readers() {
        let ontology = Ontology::build();
        let entity = ontology
            .entities
            .values()
            .find(|e| e.domain == super::super::Domain::Inference)
            .expect("the ontology declares inference entities");
        let needed = needed_segments(&ontology, &entity.id, entity);
        assert!(needed.contains("inference"));
        // inference matches its engines' GPUs against the identifiers the gpu readers
        // publish out of band (see `cached_gpu_identity`), not by pulling the gpu readers
        // into its own pass, so an inference id needs only its own segment. That is what
        // lets it sample on the independent lane, off the reader lock.
        assert!(
            !needed.contains("gpu"),
            "{} should not pull in the gpu readers: {needed:?}",
            entity.id
        );
    }

    /// A domain that produced nothing gets its `<none>` row only when it is in scope.
    #[test]
    fn missing_domain_rows_follow_the_scope() {
        let ontology = Ontology::build();
        let rows = missing_domain_rows(&ontology, &[], &scope_of(&["disk"]));
        assert!(
            rows.iter().any(|r| r.id == "disk.<none>"),
            "no disk.<none> row: {rows:?}"
        );
        assert!(rows.iter().all(|r| first_segment(&r.id) == "disk"));
    }

    /// Unbound rows are limited to the scope, and never claim a diagnostic.
    #[test]
    fn unbound_rows_are_limited_to_the_scope() {
        let ontology = Ontology::build();
        let rows = unbound_rows(&ontology, &[], &scope_of(&["memory"]));
        assert!(rows.iter().any(|r| r.id == "memory.total"), "{rows:?}");
        assert!(rows.iter().all(|r| first_segment(&r.id) == "memory"));
        assert!(rows.iter().all(|r| !r.id.contains('<')));
    }

    /// Digits masked, so a count quoted in a note does not make two passes differ.
    fn mask(text: &str) -> String {
        text.chars()
            .map(|c| if c.is_ascii_digit() { '#' } else { c })
            .collect()
    }

    /// `process.<pid>.*` rows describe whichever processes existed during one pass, so two
    /// passes never agree on them. Every other process row is still compared.
    fn is_process_instance(id: &str) -> bool {
        id.strip_prefix("process.")
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
    }

    /// `cpu.core.{n}.frequency` on Windows is the nominal clock times the kernel's delivered
    /// performance, read from a PDH counter (`windows_pdh::processor_performance_percent`).
    /// That counter returns nothing on the first call in a process, which only primes its
    /// interval, so whether a given pass reports the row as derived or unavailable depends
    /// on which pass in the process first read it. The row's declaration does not change.
    /// Only the full-pass comparison of these rows is skipped; a scoped row for one of them
    /// that the full pass lacks is still reported.
    fn is_primed_clock(id: &str) -> bool {
        id.strip_prefix("cpu.core.")
            .and_then(|rest| rest.strip_suffix(".frequency"))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    }

    /// Whether two rows for the same id state the same fact, and if not, what differs.
    fn same_reading(full: &Reading, scoped: &Reading) -> Result<(), String> {
        let mut differences = Vec::new();
        if full.provenance != scoped.provenance {
            differences.push(format!(
                "provenance {:?} in the full pass, {:?} in the segment pass",
                full.provenance, scoped.provenance
            ));
        }
        if full.unit != scoped.unit {
            differences.push(format!(
                "unit {:?} in the full pass, {:?} in the segment pass",
                full.unit, scoped.unit
            ));
        }
        if full.value.is_some() != scoped.value.is_some() {
            differences.push(format!(
                "value present={} in the full pass, present={} in the segment pass",
                full.value.is_some(),
                scoped.value.is_some()
            ));
        }
        let note = |r: &Reading| r.note.as_deref().map(mask);
        if note(full) != note(scoped) {
            differences.push(format!(
                "note {:?} in the full pass, {:?} in the segment pass",
                note(full),
                note(scoped)
            ));
        }
        if differences.is_empty() {
            Ok(())
        } else {
            Err(format!("{}: {}", full.id, differences.join("; ")))
        }
    }

    /// Every segment's pass agrees with the full pass, row for row.
    ///
    /// `get` answers from the readers its segment declares, so each answer is only as good
    /// as that declaration. A reader that emits ids in a segment it does not declare is
    /// skipped by a scoped pass, and its rows fall through to the unbound rows with a
    /// reason that is false for them. The sampled-id test cannot see this: it checks one id
    /// per domain, and which id sorts first decides whether the bug shows.
    ///
    /// One pass per segment, not per id, so the cost is one extra snapshot's worth of
    /// readers for each segment. Each pass runs the segment's readers and what they read
    /// from elsewhere (see [`CONSUMES`]).
    #[test]
    fn every_segment_pass_agrees_with_the_full_pass() {
        let ontology = Ontology::build();
        let full = pipeline(&ontology, &Scope::all());
        let full_by_id: BTreeMap<&str, &Reading> =
            full.iter().map(|r| (r.id.as_str(), r)).collect();
        let segments: BTreeSet<&str> = full.iter().map(|r| first_segment(&r.id)).collect();
        assert!(!segments.is_empty(), "the full pass produced no rows");

        let mut problems = Vec::new();
        for &segment in &segments {
            let mut scope_segments = BTreeSet::new();
            scope_segments.insert(segment.to_string());
            close_over_consumes(&mut scope_segments);
            let scoped = pipeline(&ontology, &Scope::of(scope_segments));
            let scoped_by_id: BTreeMap<&str, &Reading> =
                scoped.iter().map(|r| (r.id.as_str(), r)).collect();

            for row in full.iter().filter(|r| {
                first_segment(&r.id) == segment
                    && !is_process_instance(&r.id)
                    && !is_primed_clock(&r.id)
            }) {
                match scoped_by_id.get(row.id.as_str()) {
                    None => problems.push(format!(
                        "{}: in the full pass, absent from the {segment} pass",
                        row.id
                    )),
                    Some(other) => {
                        if let Err(problem) = same_reading(row, other) {
                            problems.push(problem);
                        }
                    }
                }
            }
            for row in scoped
                .iter()
                .filter(|r| first_segment(&r.id) == segment && !is_process_instance(&r.id))
            {
                if !full_by_id.contains_key(row.id.as_str()) {
                    problems.push(format!(
                        "{}: in the {segment} pass, absent from the full pass",
                        row.id
                    ));
                }
            }
        }
        assert!(
            problems.is_empty(),
            "{} rows disagree between the full pass and a segment pass:\n{}",
            problems.len(),
            problems.join("\n")
        );
    }

    /// The live and inventory passes, with the rows about what both left out, report what
    /// the full pass reports for each segment. This is what lets the HTTP sampler read the
    /// tiers at different rates without changing any row.
    #[test]
    fn the_two_tiers_compose_to_the_segment_pass() {
        let ontology = Ontology::build();
        let full = pipeline(&ontology, &Scope::all());
        let segments: BTreeSet<&str> = full.iter().map(|r| first_segment(&r.id)).collect();
        assert!(!segments.is_empty(), "the full pass produced no rows");

        let mut problems = Vec::new();
        for &segment in &segments {
            let live = sample_tier(segment, Tier::Live);
            let inventory = sample_tier(segment, Tier::Inventory);
            let absences = absence_rows(segment, &live, &inventory);
            let mut composed: BTreeMap<&str, &Reading> = BTreeMap::new();
            for row in live.iter().chain(&inventory).chain(&absences) {
                if composed.insert(row.id.as_str(), row).is_some() {
                    problems.push(format!("{}: produced twice by {segment}", row.id));
                }
            }
            let expected: Vec<&Reading> = full
                .iter()
                .filter(|r| first_segment(&r.id) == segment && !is_process_instance(&r.id))
                .collect();
            for row in &expected {
                match composed.get(row.id.as_str()) {
                    None => problems.push(format!("{}: absent from the two tiers", row.id)),
                    Some(other) if !is_primed_clock(&row.id) => {
                        if let Err(problem) = same_reading(row, other) {
                            problems.push(problem);
                        }
                    }
                    Some(_) => {}
                }
            }
            let known: BTreeSet<&str> = expected.iter().map(|r| r.id.as_str()).collect();
            for id in composed.keys() {
                if !known.contains(id) && !is_process_instance(id) {
                    problems.push(format!("{id}: only in the two tiers"));
                }
            }
        }
        assert!(
            problems.is_empty(),
            "{} rows disagree between the full pass and the two tiers:\n{}",
            problems.len(),
            problems.join("\n")
        );
    }

    #[test]
    fn redact_identifiers_withholds_only_identifier_values() {
        let mut readings = vec![
            Reading::measured(
                "board.serial",
                serde_json::json!("ABC-123"),
                Some(Unit::Identifier),
            ),
            Reading::measured("cpu.model", serde_json::json!("Ryzen 9"), Some(Unit::Text)),
            // An identifier that could not be read stays a gap: no value to withhold,
            // and it must not be handed a sentinel that would read as present.
            Reading::unavailable("gpu.0.uuid", Some(Unit::Identifier), "driver quiet"),
        ];

        let n = redact_identifiers(&mut readings);
        assert_eq!(n, 1, "only the one identifier carrying a value is redacted");

        // Identifier value replaced with the sentinel, reason attached, provenance
        // preserved (it was measured; it is simply not shown).
        assert_eq!(
            readings[0].value.as_ref().unwrap(),
            &serde_json::json!(REDACTED_IDENTIFIER)
        );
        assert!(readings[0]
            .note
            .as_deref()
            .unwrap()
            .contains("identifier withheld"));
        assert_eq!(readings[0].provenance, Provenance::Measured);

        // Descriptive field untouched.
        assert_eq!(
            readings[1].value.as_ref().unwrap(),
            &serde_json::json!("Ryzen 9")
        );

        // Unavailable identifier stays valueless and uncounted.
        assert!(readings[2].value.is_none());
    }
}
