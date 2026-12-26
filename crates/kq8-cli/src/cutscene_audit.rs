//! `kq8 cutscene-audit [--out FILE]`: static cutscene catalog and checker
//! (`docs/CUTSCENE-AUDIT.md`, Step 1).
//!
//! Reads every world's fresh-install archives (`data/<World>/kq.vol`,
//! `data/<World>/resource.vol`, overlaid by `<world>/patch/`), loose
//! `data/<World>/English/*.MSG`, and shared `GAME/{patch,Kq,Resource,ENGLISH}`
//! — never unpacked `<World>/` folders or `Mask.exe`.
//!
//! Writes only file names, object/animation/variable/command identifiers,
//! counts, and findings to `kq8-artifacts/logs/cutscene-audit.log` (and
//! optionally a markdown report to `--out FILE`). No raw script text.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::ExitCode;

use kq8_core::connor::special_steps;
use kq8_data::characters::{MonsterList, MonsterTypes};
use kq8_data::kq_text;
use kq8_data::msg::MessageFile;
use kq8_data::objects::movement_loops;
use kq8_data::{GameDir, VolArchive};

use crate::log::Log;

/// Worlds in the order the game visits them, then shared scripts.
const ORDER: [&str; 12] = [
    "Daventry", "CastleD", "DeadCity", "Swamp", "Gnome", "Barren",
    "IceWorld", "Snowexit", "temple1", "temple2", "temple3", "temple4",
];
const COMMON: &str = "Common";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    High,
    Warn,
    Info,
}

impl Severity {
    fn label(self) -> &'static str {
        match self {
            Severity::High => "HIGH",
            Severity::Warn => "WARN",
            Severity::Info => "INFO",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    pub severity: Severity,
    pub world: String,
    pub script: String,
    pub kind: &'static str,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AnimMoveInfo {
    orig_name: String,
    repeat: bool,
    shape: String,
}

#[derive(Default)]
struct AnimSet {
    /// lower-case movement name -> info
    moves: BTreeMap<String, AnimMoveInfo>,
}

#[derive(Default)]
struct ConnorLists {
    base_anm: String,
    short_anms: Vec<String>,
    long_anms: Vec<String>,
}

impl ConnorLists {
    fn load(game: &GameDir) -> Self {
        let mut out = ConnorLists {
            base_anm: "conner.anm".into(),
            short_anms: Vec::new(),
            long_anms: Vec::new(),
        };
        let bytes = game
            .find("GAME/patch/Connor.kq")
            .or_else(|| game.find("GAME/Kq/Connor.kq"))
            .and_then(|p| fs::read(p).ok());
        let Some(bytes) = bytes else { return out };
        let file = kq_text::parse(&bytes);
        let Some(section) = file.first() else { return out };
        if let Some(af) = section.get("animFile").map(str::trim).filter(|s| !s.is_empty()) {
            out.base_anm = base_lower(af);
        }
        let read_lists = |key: &str| -> Vec<String> {
            section
                .get(key)
                .and_then(|n| file.iter().find(|s| s.name.eq_ignore_ascii_case(n.trim())))
                .map(|s| {
                    s.entries
                        .iter()
                        .filter(|(k, _)| {
                            let kl = k.to_ascii_lowercase();
                            kl.starts_with("animlist") && kl.len() > "animlist".len()
                        })
                        .filter_map(|(_, v)| {
                            let mut w = v.split_whitespace();
                            let weapon = w.next()?;
                            if weapon.eq_ignore_ascii_case("NoRanged") {
                                return None;
                            }
                            Some(base_lower(w.next()?))
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        out.short_anms = read_lists("ShortAnimList");
        out.long_anms = read_lists("LongAnimList");
        out.short_anms.sort();
        out.short_anms.dedup();
        out.long_anms.sort();
        out.long_anms.dedup();
        out
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Statement {
    words: Vec<String>,
    /// True when this statement appeared after `;` on the same source line.
    after_semicolon: bool,
}

#[derive(Default)]
struct ScriptFacts {
    file: String,
    file_lc: String,
    is_cutscene: bool,
    hands_off_on: usize,
    hands_off_off: usize,
    has_hands_off_dynamic: bool,
    has_goworld: bool,
    has_credits_or_kill: bool,
    has_connor_die: bool,
    has_cue_any: bool,
    has_cue_300: bool,
    has_state_change_notify: bool,
    has_talk_complete: bool,
    triggers: BTreeSet<String>,
    branch_vars: BTreeSet<String>,
    markers: BTreeSet<&'static str>,
    /// Literal objects or scripts invoked via `sendEvent` / script call.
    handoff_targets: BTreeSet<String>,
    /// True if `sendEvent` targets a `$var` (not `$1`).
    has_dynamic_send_event: bool,
    /// Actors with `getEndLoop <who> <listener> 1`.
    endloop_on: Vec<(String, String, bool)>, // (who, listener, listener_is_self)
    /// `KQMonster::setState <who> Special <items>` (items, after_semicolon)
    specials: Vec<(String, String, bool)>,
    /// `KQMonster::changeAnmFile <who> <file>` (who, file, after_semicolon)
    change_anms: Vec<(String, String, bool)>,
    /// `KQConner::setDoMode <mode> <mv>`
    set_do_modes: Vec<(String, String)>,
    /// `loadAnim <name> <file>`
    load_anims: Vec<(String, String)>,
    /// `sendEvent <delay> <who> KQAnimPlayEvent <mv>`
    anim_play_events: Vec<(String, String)>,
    /// `KQMonster::speak` literal tuples `(file, noun, verb, case, seq)`.
    speaks: Vec<(u16, u8, u8, u8, u8)>,
    /// `KQMonster::testMessage` literal target tuples `(file, noun, verb, case, seq, has_seq)`.
    test_messages: Vec<(u16, u8, u8, u8, u8, bool)>,
    /// Target object checks `(cmd, literal_name)`.
    object_refs: Vec<(&'static str, String)>,
    /// `loadKQ` / `loadAnim` spawned literal object names.
    spawned_names: BTreeSet<String>,
    /// `loadKQ <file>` filenames (lower-case) for hand-off reachability.
    loaded_kq_files: BTreeSet<String>,
    /// `KQObject::setScript <obj> <script>` pairs.
    set_scripts: Vec<(String, String)>,
    /// Script files called directly by name.
    script_calls: BTreeSet<String>,
    /// `sendEvent` target names (literal, lower-case) that are not `$1`.
    send_event_targets: BTreeSet<String>,
    /// Literal `INVITEM_...` names referenced in `test $3/$4 ==` or `checkInventory`.
    checked_items: Vec<String>,
}

impl ScriptFacts {
    fn has_direct_exit(&self) -> bool {
        self.hands_off_off > 0
            || self.has_hands_off_dynamic
            || self.has_goworld
            || self.has_credits_or_kill
            || self.has_connor_die
    }
}

#[derive(Default)]
struct WorldData {
    name: &'static str,
    kq_files: Vec<(String, Vec<u8>)>,
    scripts: BTreeMap<String, (String, Vec<u8>)>, // lower-case -> (orig, bytes)
    anms: BTreeMap<String, AnimSet>,
    /// lower-case asset filenames (.kqs, .dts, .anm, .kq, etc.) in this world's kq.vol/patch/resource.vol
    assets: BTreeSet<String>,
    /// `(file, noun, verb, case, seq)` present in `data/<World>/English/*.MSG`
    messages: BTreeSet<(u16, u8, u8, u8, u8)>,
    /// Object name (lower-case) -> (orig_name, class_type)
    objects: BTreeMap<String, (String, String)>,
    /// Object name (lower-case) -> script file (lower-case)
    obj_script: BTreeMap<String, String>,
    /// Script file (lower-case) -> list of `(owner_name, owner_class)`
    script_owners: BTreeMap<String, Vec<(String, String)>>,
    /// Object name (lower-case) -> `.anm` file (lower-case)
    obj_anm: BTreeMap<String, String>,
    /// Object name (lower-case) -> placement `[x, y, z]`
    obj_pos: BTreeMap<String, [f32; 3]>,
    /// Object name (lower-case) -> accepted item names (`acceptsInventory`)
    obj_accepts: BTreeMap<String, Vec<String>>,
    /// `.kq` filename (lower-case) -> `script` / `scriptName` (lower-case)
    kq_script: BTreeMap<String, String>,
    /// Monster type (lower-case) -> `.kq` filename (lower-case) (only populated on Common)
    monster_types: BTreeMap<String, String>,
}

pub fn run(game: &GameDir, out: Option<&str>, manifest: Option<&str>) -> ExitCode {
    let mut log = match Log::create("cutscene-audit") {
        Ok(l) => l,
        Err(e) => {
            eprintln!("error: cannot create log file: {e}");
            return ExitCode::FAILURE;
        }
    };
    log.summary(format!("cutscene-audit: game folder {}", game.root().display()));
    log.summary(format!("log file: {}", log.path().display()));

    let connor = ConnorLists::load(game);
    let mut common = load_common(game);
    if let Some(bytes) = game
        .find("GAME/patch/Monstats.mtl")
        .or_else(|| game.find("GAME/Kq/Monstats.mtl"))
        .and_then(|p| fs::read(p).ok())
    {
        let (types, _) = MonsterTypes::parse(&bytes);
        for t in types.types {
            common.monster_types.insert(t.name.to_ascii_lowercase(), base_lower(&t.file));
        }
    }
    let common_kq_index: BTreeMap<String, &Vec<u8>> = common
        .kq_files
        .iter()
        .map(|(n, b)| (n.to_ascii_lowercase(), b))
        .collect();

    let mut worlds: Vec<WorldData> = Vec::with_capacity(ORDER.len());
    let mut all_assets: BTreeSet<String> = common.assets.clone();
    let mut all_messages: BTreeSet<(u16, u8, u8, u8, u8)> = common.messages.clone();
    let mut all_anms: BTreeMap<String, &AnimSet> = BTreeMap::new();
    for (k, v) in &common.anms {
        all_anms.insert(k.clone(), v);
    }

    for world_name in ORDER {
        let wd = load_world(game, world_name, &common, &common_kq_index);
        for a in &wd.assets {
            all_assets.insert(a.clone());
        }
        for &m in &wd.messages {
            all_messages.insert(m);
        }
        worlds.push(wd);
    }
    // Index .anm files across worlds too (as a fallback when an .anm lives elsewhere).
    let mut global_anms: BTreeMap<String, AnimSet> = BTreeMap::new();
    for (k, v) in &common.anms {
        global_anms.entry(k.clone()).or_insert_with(|| AnimSet { moves: v.moves.clone() });
    }
    for wd in &worlds {
        for (k, v) in &wd.anms {
            global_anms.entry(k.clone()).or_insert_with(|| AnimSet { moves: v.moves.clone() });
        }
    }

    let mut all_findings: Vec<Finding> = Vec::new();
    let mut catalog_lines: Vec<String> = Vec::new();
    let mut world_summaries: Vec<(String, usize, usize, usize, usize, usize)> = Vec::new(); // (world, scripts, cutscenes, high, warn, info)
    let mut manifest_out = String::from("# Auto-generated cutscene audit manifest (kq8 cutscene-audit --manifest)\n# Re-run to refresh. Commented entries need hand-curated triggers.\n\n");
    let mut manifest_counts: Vec<(String, usize, usize)> = Vec::new(); // (world, runnable, manual)

    for wd in &mut worlds {
        let (facts_map, findings) = audit_world(wd, &common, &connor, &all_assets, &all_messages, &global_anms);
        if manifest.is_some() {
            let (chunk, runnable, manual) = generate_world_manifest(wd, &facts_map);
            manifest_out.push_str(&chunk);
            manifest_counts.push((wd.name.to_string(), runnable, manual));
        }
        let cs_count = facts_map.values().filter(|f| f.is_cutscene).count();
        let high = findings.iter().filter(|f| f.severity == Severity::High).count();
        let warn = findings.iter().filter(|f| f.severity == Severity::Warn).count();
        let info = findings.iter().filter(|f| f.severity == Severity::Info).count();
        world_summaries.push((wd.name.to_string(), facts_map.len(), cs_count, high, warn, info));

        catalog_lines.push(format!("\n## World: {} ({} scripts, {} cutscenes)", wd.name, facts_map.len(), cs_count));
        // Build callers map: target_script_lc -> set of caller script names.
        let mut callers: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for f in facts_map.values() {
            for target_sc in &f.script_calls {
                callers.entry(target_sc.clone()).or_default().insert(f.file.clone());
            }
            for target_obj in &f.send_event_targets {
                if let Some(target_sc) = wd.obj_script.get(target_obj) {
                    if target_sc != &f.file_lc {
                        callers.entry(target_sc.clone()).or_default().insert(f.file.clone());
                    }
                }
            }
        }
        for f in facts_map.values().filter(|f| f.is_cutscene) {
            let owners = wd
                .script_owners
                .get(&f.file_lc)
                .map(|v| {
                    v.iter()
                        .map(|(n, c)| if c.is_empty() { n.clone() } else { format!("{n}({c})") })
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            let called_by = callers
                .get(&f.file_lc)
                .map(|s| s.iter().cloned().collect::<Vec<_>>().join(", "))
                .unwrap_or_default();
            let triggers = f.triggers.iter().cloned().collect::<Vec<_>>().join(", ");
            let branches = f.branch_vars.iter().cloned().collect::<Vec<_>>().join(", ");
            let markers = f.markers.iter().copied().collect::<Vec<_>>().join(", ");
            let mut exits = Vec::new();
            if f.hands_off_off > 0 { exits.push(format!("handsOff 0 (x{})", f.hands_off_off)); }
            if f.has_hands_off_dynamic { exits.push("handsOff $var".into()); }
            if f.has_goworld { exits.push("goworld".into()); }
            if f.has_credits_or_kill { exits.push("doCredits/killGame".into()); }
            if f.has_connor_die { exits.push("Die".into()); }
            if !f.handoff_targets.is_empty() {
                exits.push(format!("handoff({})", f.handoff_targets.iter().cloned().collect::<Vec<_>>().join(", ")));
            }
            catalog_lines.push(format!(
                "- {} | handsOff 1:{} 0:{} | markers: [{}] | exits: [{}] | triggers: [{}] | owners: [{}] | callers: [{}] | branches: [{}]",
                f.file,
                f.hands_off_on,
                f.hands_off_off,
                markers,
                exits.join(", "),
                triggers,
                owners,
                called_by,
                branches,
            ));
        }

        for finding in findings {
            all_findings.push(finding);
        }
    }

    // Also audit shared Common scripts lightly.
    let (common_facts, common_findings) = audit_world(&mut common, &WorldData::default(), &connor, &all_assets, &all_messages, &global_anms);
    let common_cs = common_facts.values().filter(|f| f.is_cutscene).count();
    let c_high = common_findings.iter().filter(|f| f.severity == Severity::High).count();
    let c_warn = common_findings.iter().filter(|f| f.severity == Severity::Warn).count();
    let c_info = common_findings.iter().filter(|f| f.severity == Severity::Info).count();
    world_summaries.push((COMMON.to_string(), common_facts.len(), common_cs, c_high, c_warn, c_info));
    all_findings.extend(common_findings);

    all_findings.sort();

    let total_scripts: usize = world_summaries.iter().map(|s| s.1).sum();
    let total_cs: usize = world_summaries.iter().map(|s| s.2).sum();
    let total_high = all_findings.iter().filter(|f| f.severity == Severity::High).count();
    let total_warn = all_findings.iter().filter(|f| f.severity == Severity::Warn).count();
    let total_info = all_findings.iter().filter(|f| f.severity == Severity::Info).count();

    log.summary(format!(
        "summary: {total_scripts} scripts, {total_cs} cutscene scripts; findings: {total_high} HIGH, {total_warn} WARN, {total_info} INFO"
    ));
    for (w, sc, cs, h, wn, i) in &world_summaries {
        log.summary(format!("  {w:<10} scripts={sc:<4} cutscenes={cs:<3} HIGH={h:<3} WARN={wn:<3} INFO={i}"));
    }

    log.summary("\nHIGH findings:");
    for f in all_findings.iter().filter(|f| f.severity == Severity::High) {
        log.summary(format!("  [HIGH] {}/{} ({}): {}", f.world, f.script, f.kind, f.detail));
    }

    log.detail("\n=== WARN FINDINGS ===");
    for f in all_findings.iter().filter(|f| f.severity == Severity::Warn) {
        log.detail(format!("  [WARN] {}/{} ({}): {}", f.world, f.script, f.kind, f.detail));
    }
    log.detail("\n=== INFO FINDINGS ===");
    for f in all_findings.iter().filter(|f| f.severity == Severity::Info) {
        log.detail(format!("  [INFO] {}/{} ({}): {}", f.world, f.script, f.kind, f.detail));
    }
    log.detail("\n=== CUTSCENE CATALOG ===");
    for line in &catalog_lines {
        log.detail(line);
    }

    if let Some(out_path) = out {
        let md = render_markdown(
            &world_summaries,
            total_scripts,
            total_cs,
            &all_findings,
            &catalog_lines,
        );
        if let Err(e) = fs::write(out_path, md) {
            eprintln!("error: {out_path}: {e}");
            return ExitCode::FAILURE;
        }
        println!("written: {out_path}");
    }

    if let Some(manifest_path) = manifest {
        if let Some(parent) = Path::new(manifest_path).parent() {
            if !parent.as_os_str().is_empty() {
                let _ = fs::create_dir_all(parent);
            }
        }
        if let Err(e) = fs::write(manifest_path, &manifest_out) {
            eprintln!("error: {manifest_path}: {e}");
            return ExitCode::FAILURE;
        }
        let total_run: usize = manifest_counts.iter().map(|c| c.1).sum();
        let total_man: usize = manifest_counts.iter().map(|c| c.2).sum();
        log.summary(format!(
            "\nmanifest: written {manifest_path} ({total_run} runnable scenario(s), {total_man} manual-trigger stub(s))"
        ));
        for (w, r, m) in &manifest_counts {
            log.summary(format!("  {w:<10} runnable={r:<3} manual={m}"));
        }
    }

    ExitCode::SUCCESS
}

fn render_markdown(
    world_summaries: &[(String, usize, usize, usize, usize, usize)],
    total_scripts: usize,
    total_cs: usize,
    findings: &[Finding],
    catalog_lines: &[String],
) -> String {
    let mut s = String::new();
    s.push_str("# Cutscene Audit (Static)\n\n");
    s.push_str("Generated by `kq8 cutscene-audit`. Contains only identifiers, counts, and findings (no raw script text).\n\n");
    let high = findings.iter().filter(|f| f.severity == Severity::High).count();
    let warn = findings.iter().filter(|f| f.severity == Severity::Warn).count();
    let info = findings.iter().filter(|f| f.severity == Severity::Info).count();
    s.push_str(&format!(
        "Total: **{total_scripts}** scripts, **{total_cs}** cutscene scripts, **{high}** HIGH, **{warn}** WARN, **{info}** INFO.\n\n"
    ));
    s.push_str("| World | Scripts | Cutscenes | HIGH | WARN | INFO |\n");
    s.push_str("| --- | ---: | ---: | ---: | ---: | ---: |\n");
    for (w, sc, cs, h, wn, i) in world_summaries {
        s.push_str(&format!("| {w} | {sc} | {cs} | {h} | {wn} | {i} |\n"));
    }
    s.push_str("\n## Findings\n\n");
    for sev in [Severity::High, Severity::Warn, Severity::Info] {
        let items: Vec<_> = findings.iter().filter(|f| f.severity == sev).collect();
        if items.is_empty() {
            continue;
        }
        s.push_str(&format!("### {} ({})\n\n", sev.label(), items.len()));
        for f in items {
            s.push_str(&format!("- `{}/{}` **{}**: {}\n", f.world, f.script, f.kind, f.detail));
        }
        s.push('\n');
    }
    s.push_str("## Catalog\n");
    for line in catalog_lines {
        s.push_str(line);
        s.push('\n');
    }
    s
}

fn base_lower(path: &str) -> String {
    path.trim()
        .trim_matches('"')
        .trim_matches('\'')
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn stem_lower(path: &str) -> String {
    let b = base_lower(path);
    b.rsplit_once('.').map_or(b.clone(), |(s, _)| s.to_string())
}

fn bytes_to_text(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| b as char).collect()
}

/// Splits a `.cs` source line into statements separated by `;` outside single quotes,
/// stripping `#` comments and parsing quoted tokens cleanly.
pub(crate) fn parse_statements(line: &str) -> Vec<Statement> {
    let line = line.split('#').next().unwrap_or("");
    let mut out = vec![Statement { words: Vec::new(), after_semicolon: false }];
    let mut chars = line.chars().peekable();
    let mut single = false;
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c == ';' && !single {
            chars.next();
            out.push(Statement { words: Vec::new(), after_semicolon: true });
        } else if c == '"' && !single {
            chars.next();
            let w: String = chars.by_ref().take_while(|&c| c != '"').collect();
            out.last_mut().unwrap().words.push(w);
        } else {
            let mut w = String::new();
            let mut had = false;
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() || (c == ';' && !single) {
                    break;
                }
                chars.next();
                if c == '\'' {
                    single = !single;
                    had = true;
                    continue;
                }
                w.push(c);
            }
            if !w.is_empty() || had {
                out.last_mut().unwrap().words.push(w);
            }
        }
    }
    out.retain(|s| !s.words.is_empty());
    out
}

fn parse_anm_bytes(bytes: &[u8]) -> Option<AnimSet> {
    let file = kq_text::parse(bytes);
    let list_sec = file.iter().find(|s| {
        s.get("classType")
            .is_some_and(|c| c.trim().eq_ignore_ascii_case("KQAnimLoopList"))
    })?;
    let mut stub = kq_text::Section::default();
    stub.name = "__audit__".into();
    stub.entries.push(("animLoops".into(), list_sec.name.clone()));
    let mut combined = Vec::with_capacity(file.len() + 1);
    combined.push(stub);
    combined.extend(file);
    let loops = movement_loops(&combined, &combined[0]).ok().flatten()?;
    let mut moves = BTreeMap::new();
    for (name, cl) in loops {
        moves.insert(
            name.to_ascii_lowercase(),
            AnimMoveInfo {
                orig_name: name,
                repeat: cl.repeat,
                shape: cl.shape,
            },
        );
    }
    Some(AnimSet { moves })
}

fn load_msgs_in_dir(dir: &Path, out: &mut BTreeSet<(u16, u8, u8, u8, u8)>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let Some(fname) = p.file_name().and_then(|n| n.to_str()) else { continue };
        let Some(num_str) = fname.strip_suffix(".MSG").or_else(|| fname.strip_suffix(".msg")) else { continue };
        let Ok(file_num) = num_str.parse::<u16>() else { continue };
        let Ok(bytes) = fs::read(&p) else { continue };
        if let Ok(mf) = MessageFile::parse(file_num, &bytes) {
            for l in mf.lines {
                out.insert((l.tuple.file, l.tuple.noun, l.tuple.verb, l.tuple.case, l.tuple.seq));
            }
        }
    }
}

fn load_common(game: &GameDir) -> WorldData {
    let mut wd = WorldData { name: COMMON, ..Default::default() };
    let mut seen_kq = BTreeSet::new();
    for folder in ["GAME/patch", "GAME/Kq"] {
        let Some(dir) = game.find(folder) else { continue };
        let mut paths: Vec<_> = fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        paths.sort();
        for p in paths {
            let Some(name) = p.file_name().and_then(|n| n.to_str()).map(str::to_string) else { continue };
            let lc = name.to_ascii_lowercase();
            wd.assets.insert(lc.clone());
            if !seen_kq.insert(lc.clone()) {
                continue;
            }
            let Ok(bytes) = fs::read(&p) else { continue };
            if lc.ends_with(".cs") {
                wd.scripts.insert(lc, (name, bytes));
            } else if lc.ends_with(".anm") {
                if let Some(a) = parse_anm_bytes(&bytes) {
                    wd.anms.insert(lc, a);
                }
            } else if lc.ends_with(".kq") {
                wd.kq_files.push((name, bytes));
            }
        }
    }
    if let Some(dir) = game.find("GAME/Resource") {
        for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
            if let Some(n) = e.file_name().to_str() {
                wd.assets.insert(n.to_ascii_lowercase());
            }
        }
    }
    if let Some(dir) = game.find("GAME/ENGLISH") {
        load_msgs_in_dir(&dir, &mut wd.messages);
    }
    wd
}

fn load_world(
    game: &GameDir,
    world_name: &'static str,
    common: &WorldData,
    common_kq_index: &BTreeMap<String, &Vec<u8>>,
) -> WorldData {
    let mut wd = WorldData { name: world_name, ..Default::default() };
    let mut files: BTreeMap<String, (String, Vec<u8>)> = BTreeMap::new();
    if let Some(path) = game.volume_path(world_name, "kq") {
        if let Ok(vol) = VolArchive::open(&path) {
            for e in vol.entries() {
                let lc = e.name.to_ascii_lowercase();
                wd.assets.insert(lc.clone());
                if let Ok(u) = vol.unpack(e) {
                    files.insert(lc, (e.name.clone(), u.data));
                }
            }
        }
    }
    // Overlay official 1.03 `<world>/patch/`.
    if let Some(patch_dir) = game.find(&format!("{world_name}/patch")) {
        let mut paths: Vec<_> = fs::read_dir(&patch_dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        paths.sort();
        for p in paths {
            let Some(name) = p.file_name().and_then(|n| n.to_str()).map(str::to_string) else { continue };
            let lc = name.to_ascii_lowercase();
            wd.assets.insert(lc.clone());
            if let Ok(bytes) = fs::read(&p) {
                files.insert(lc, (name, bytes));
            }
        }
    }
    if let Some(path) = game.volume_path(world_name, "resource") {
        if let Ok(vol) = VolArchive::open(&path) {
            for e in vol.entries() {
                wd.assets.insert(e.name.to_ascii_lowercase());
            }
        }
    }
    if let Some(dir) = game.find(&format!("data/{world_name}/English")) {
        load_msgs_in_dir(&dir, &mut wd.messages);
    }

    for (lc, (name, bytes)) in files {
        if lc.ends_with(".cs") {
            wd.scripts.insert(lc, (name, bytes));
        } else if lc.ends_with(".anm") {
            if let Some(a) = parse_anm_bytes(&bytes) {
                wd.anms.insert(lc, a);
            }
        } else if lc.ends_with(".kq") {
            wd.kq_files.push((name, bytes));
        }
    }

    // Index `.kq` files and `monsters.kq`.
    let kq_bytes_by_name: BTreeMap<String, Vec<u8>> = wd
        .kq_files
        .iter()
        .map(|(n, b)| (n.to_ascii_lowercase(), b.clone()))
        .collect();
    for (name, bytes) in &wd.kq_files {
        let secs = kq_text::parse(bytes);
        let Some(first) = secs.first() else { continue };
        let class = first.get("classType").unwrap_or("").trim().to_string();
        if class.eq_ignore_ascii_case("KQMonsterManager") {
            let (list, _) = MonsterList::from_section(first);
            for m in list.lines {
                let m_lc = m.name.to_ascii_lowercase();
                let mut m_class = "KQMonster".to_string();
                let type_kq = common.monster_types.get(&m.type_name.to_ascii_lowercase());
                let src_bytes = type_kq.and_then(|f| {
                    kq_bytes_by_name.get(f).or_else(|| common_kq_index.get(f).copied())
                });
                if let Some(tb) = src_bytes {
                    let tsecs = kq_text::parse(tb);
                    if let Some(tf) = tsecs.first() {
                        if let Some(c) = tf.get("classType").map(str::trim).filter(|s| !s.is_empty()) {
                            m_class = c.to_string();
                        }
                        if let Some(sc) = tf.get("script").or_else(|| tf.get("scriptName")).map(base_lower).filter(|s| s.ends_with(".cs")) {
                            wd.obj_script.insert(m_lc.clone(), sc.clone());
                            wd.script_owners.entry(sc).or_default().push((m.name.clone(), m_class.clone()));
                        }
                        if let Some(af) = tf.get("animFile").map(base_lower).filter(|s| s.ends_with(".anm")) {
                            wd.obj_anm.insert(m_lc.clone(), af);
                        }
                    }
                }
                wd.obj_pos.entry(m_lc.clone()).or_insert(m.position);
                wd.objects.insert(m_lc, (m.name, m_class));
            }
            continue;
        }
        let stem = stem_lower(name);
        let obj_name = first.name.trim().to_string();
        let obj_lc = if obj_name.is_empty() { stem.clone() } else { obj_name.to_ascii_lowercase() };
        wd.objects.entry(stem.clone()).or_insert_with(|| (stem.clone(), class.clone()));
        wd.objects.entry(obj_lc.clone()).or_insert_with(|| (obj_name.clone(), class.clone()));
        if let (Some(Ok(x)), Some(Ok(y)), Some(Ok(z))) = (
            first.number("locX"),
            first.number("locY"),
            first.number("locZ"),
        ) {
            let p = [x as f32, y as f32, z as f32];
            wd.obj_pos.entry(stem.clone()).or_insert(p);
            wd.obj_pos.entry(obj_lc.clone()).or_insert(p);
        }
        if let Some(acc) = first.get("acceptsInventory").map(str::trim).filter(|s| !s.is_empty()) {
            let items: Vec<String> = acc
                .split(|c: char| c == ',' || c.is_whitespace())
                .map(|s| s.trim().trim_matches('"').trim_matches('\''))
                .filter(|s| {
                    !s.is_empty()
                        && !s.eq_ignore_ascii_case("none")
                        && !s.eq_ignore_ascii_case("all")
                        && !s.eq_ignore_ascii_case("invitem_all")
                })
                .map(str::to_string)
                .collect();
            if !items.is_empty() {
                wd.obj_accepts.entry(stem.clone()).or_insert_with(|| items.clone());
                wd.obj_accepts.entry(obj_lc.clone()).or_insert(items);
            }
        }
        if let Some(sc) = first.get("script").or_else(|| first.get("scriptName")).map(base_lower).filter(|s| s.ends_with(".cs")) {
            wd.kq_script.insert(name.to_ascii_lowercase(), sc.clone());
            wd.obj_script.entry(stem.clone()).or_insert_with(|| sc.clone());
            wd.obj_script.entry(obj_lc.clone()).or_insert_with(|| sc.clone());
            wd.script_owners.entry(sc).or_default().push((obj_name.clone(), class.clone()));
        }
        if let Some(af) = first.get("animFile").map(base_lower).filter(|s| s.ends_with(".anm")) {
            wd.obj_anm.entry(stem).or_insert_with(|| af.clone());
            wd.obj_anm.entry(obj_lc).or_insert(af);
        }
    }
    // Extract startup placements from `newWorld.cs` and scripts it calls directly.
    let mut startup_todo = vec!["newworld.cs".to_string()];
    let mut startup_seen = BTreeSet::new();
    while let Some(sc_lc) = startup_todo.pop() {
        if !startup_seen.insert(sc_lc.clone()) {
            continue;
        }
        let Some((_, bytes)) = wd.scripts.get(&sc_lc) else { continue };
        let txt = bytes_to_text(bytes);
        for raw_line in txt.lines() {
            for stmt in parse_statements(raw_line) {
                let w = strip_if_eval(&stmt.words);
                let Some(cmd) = w.first() else { continue };
                let cmd_lc = cmd.to_ascii_lowercase();
                if cmd_lc == "loadkq" {
                    // `loadKQ <file> <name> <x> <y> <z> ...`
                    if w.len() >= 6 {
                        if let (Ok(x), Ok(y), Ok(z)) = (w[3].parse::<f32>(), w[4].parse::<f32>(), w[5].parse::<f32>()) {
                            let key = if w[2] == "@" { stem_lower(&w[1]) } else { w[2].to_ascii_lowercase() };
                            wd.obj_pos.insert(key, [x, y, z]);
                        }
                    }
                } else if cmd_lc == "move" && w.len() >= 6 && !w[1].starts_with('$') {
                    // `move <obj> <flags> <x> <y> <z> ...`
                    if let (Ok(x), Ok(y), Ok(z)) = (w[3].parse::<f32>(), w[4].parse::<f32>(), w[5].parse::<f32>()) {
                        wd.obj_pos.insert(w[1].to_ascii_lowercase(), [x, y, z]);
                    }
                } else {
                    let as_cs = if cmd_lc.contains('.') { cmd_lc } else { format!("{cmd_lc}.cs") };
                    if wd.scripts.contains_key(&as_cs) {
                        startup_todo.push(as_cs);
                    }
                }
            }
        }
    }
    wd
}

fn strip_if_eval(words: &[String]) -> &[String] {
    let rest = match words.first().map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("if") => &words[1..],
        Some("else") if words.get(1).is_some_and(|x| x.eq_ignore_ascii_case("if")) => &words[2..],
        _ => words,
    };
    if rest.first().is_some_and(|x| x.eq_ignore_ascii_case("eval")) {
        &rest[1..]
    } else {
        rest
    }
}

fn parse_tuple_u8(slice: &[String]) -> Option<(u16, u8, u8, u8, u8)> {
    if slice.len() < 5 {
        return None;
    }
    let f = slice[0].parse::<u32>().ok()? as u16;
    let n = slice[1].parse::<u32>().ok()? as u8;
    let v = slice[2].parse::<u32>().ok()? as u8;
    let c = slice[3].parse::<u32>().ok()? as u8;
    let s = slice[4].parse::<u32>().ok()? as u8;
    Some((f, n, v, c, s))
}

fn parse_tuple_4(slice: &[String]) -> Option<(u16, u8, u8, u8, u8)> {
    if slice.len() < 4 {
        return None;
    }
    let f = slice[0].parse::<u32>().ok()? as u16;
    let n = slice[1].parse::<u32>().ok()? as u8;
    let v = slice[2].parse::<u32>().ok()? as u8;
    let c = slice[3].parse::<u32>().ok()? as u8;
    Some((f, n, v, c, 0))
}

fn scan_script(file: &str, text: &str, known_scripts: &BTreeSet<String>) -> ScriptFacts {
    let mut f = ScriptFacts {
        file: file.to_string(),
        file_lc: file.to_ascii_lowercase(),
        ..Default::default()
    };

    for raw_line in text.lines() {
        for stmt in parse_statements(raw_line) {
            let w = strip_if_eval(&stmt.words);
            let Some(cmd) = w.first() else { continue };
            let cmd_lc = cmd.to_ascii_lowercase();

            if cmd_lc == "test" {
                if let [_, a, _op, b, ..] = w {
                    let a_clean = a.trim_matches('"');
                    let b_clean = b.trim_matches('"');
                    if a_clean == "$2" && !b_clean.starts_with('$') {
                        f.triggers.insert(b_clean.to_string());
                        if b_clean.eq_ignore_ascii_case("Cue") {
                            f.has_cue_any = true;
                        }
                        if b_clean.eq_ignore_ascii_case("TalkComplete") {
                            f.has_talk_complete = true;
                        }
                    } else if a_clean == "$3" && b_clean == "300" {
                        f.has_cue_300 = true;
                    } else if a_clean.starts_with('$')
                        && !matches!(a_clean, "$1" | "$2" | "$3" | "$4" | "$5" | "$6" | "$7")
                    {
                        f.branch_vars.insert(a_clean.to_string());
                    }
                    if b_clean == "300" && a_clean.starts_with("$3") {
                        f.has_cue_300 = true;
                    }
                    if matches!(a_clean, "$3" | "$4")
                        && b_clean.len() > 8
                        && b_clean[..8].eq_ignore_ascii_case("invitem_")
                        && !b_clean.eq_ignore_ascii_case("invitem_all")
                        && !f.checked_items.iter().any(|x| x.eq_ignore_ascii_case(b_clean))
                    {
                        f.checked_items.push(b_clean.to_string());
                    }
                }
                continue;
            }

            if matches!(cmd_lc.as_str(), "else" | "endif" | "echo" | "set") {
                continue;
            }

            // Direct script call (`other.cs` or `other`).
            let as_cs = if cmd_lc.contains('.') { cmd_lc.clone() } else { format!("{cmd_lc}.cs") };
            if known_scripts.contains(&as_cs) {
                f.script_calls.insert(as_cs.clone());
                f.handoff_targets.insert(as_cs);
                continue;
            }

            match cmd_lc.as_str() {
                "handsoff" => {
                    f.is_cutscene = true;
                    f.markers.insert("handsOff");
                    match w.get(1).map(|s| s.as_str()) {
                        Some("1") => f.hands_off_on += 1,
                        Some("0") => f.hands_off_off += 1,
                        Some(v) if v.starts_with('$') => f.has_hands_off_dynamic = true,
                        _ => {}
                    }
                }
                "goworld" => f.has_goworld = true,
                "docredits" | "killgame" => f.has_credits_or_kill = true,
                "getendloop" => {
                    f.is_cutscene = true;
                    f.markers.insert("getEndLoop");
                    if let (Some(who), Some(listener), Some(flag)) = (w.get(1), w.get(2), w.get(3)) {
                        if flag == "1" {
                            let is_self = listener == "$1";
                            f.endloop_on.push((who.clone(), listener.clone(), is_self));
                        }
                        if !is_special_target(who) {
                            f.object_refs.push(("getEndLoop", who.clone()));
                        }
                        if !is_self_or_special_target(listener) {
                            f.object_refs.push(("getEndLoop", listener.clone()));
                        }
                    }
                }
                "kqcamera::flytocamloc" => {
                    f.is_cutscene = true;
                    f.markers.insert("flyToCamLoc");
                }
                "kqconner::walkto" => {
                    f.is_cutscene = true;
                    f.markers.insert("walkTo");
                    if let Some(listener) = w.get(3) {
                        if listener != "$1" && !listener.starts_with('$') && !is_special_target(listener) {
                            f.send_event_targets.insert(listener.to_ascii_lowercase());
                            f.handoff_targets.insert(listener.clone());
                        }
                    }
                }
                "pointandcue" => {
                    f.is_cutscene = true;
                    f.markers.insert("pointAndCue");
                }
                "kqconner::conversation" => {
                    f.markers.insert("conversation");
                }
                "playavi" => {
                    f.markers.insert("playAvi");
                }
                "kqmonster::statechangenotify" => {
                    f.has_state_change_notify = true;
                    f.markers.insert("stateChangeNotify");
                }
                "kqmonster::checkinventory" => {
                    if let Some(item) = w.get(2) {
                        if item.len() > 8
                            && item[..8].eq_ignore_ascii_case("invitem_")
                            && !f.checked_items.iter().any(|x| x.eq_ignore_ascii_case(item))
                        {
                            f.checked_items.push(item.clone());
                        }
                    }
                }
                "kqmonster::setstate" => {
                    if let (Some(who), Some(state)) = (w.get(1), w.get(2)) {
                        if who.eq_ignore_ascii_case("connor") && state.eq_ignore_ascii_case("die") {
                            f.has_connor_die = true;
                        }
                        if state.eq_ignore_ascii_case("special") {
                            f.is_cutscene = true;
                            f.markers.insert("Special");
                            let items = w[3..].join(",");
                            if items.to_ascii_lowercase().contains("killconnor") {
                                f.has_connor_die = true;
                            }
                            f.specials.push((who.clone(), items, stmt.after_semicolon));
                        }
                        if !is_special_target(who) {
                            f.object_refs.push(("setState", who.clone()));
                        }
                    }
                }
                "kqmonster::changeanmfile" => {
                    f.is_cutscene = true;
                    f.markers.insert("changeAnmFile");
                    if let (Some(who), Some(anm)) = (w.get(1), w.get(2)) {
                        f.change_anms.push((who.clone(), anm.clone(), stmt.after_semicolon));
                        if !is_special_target(who) {
                            f.object_refs.push(("changeAnmFile", who.clone()));
                        }
                    }
                }
                "kqconner::setdomode" => {
                    if let (Some(mode), Some(mv)) = (w.get(1), w.get(2)) {
                        if !mv.is_empty() && !mv.starts_with('$') {
                            f.set_do_modes.push((mode.clone(), mv.clone()));
                        }
                    }
                }
                "loadanim" => {
                    if let (Some(name), Some(file_arg)) = (w.get(1), w.get(2)) {
                        if !name.starts_with('$') {
                            f.spawned_names.insert(name.to_ascii_lowercase());
                        }
                        f.load_anims.push((name.clone(), file_arg.clone()));
                    }
                }
                "loadkq" => {
                    // `loadKQ <file> [name]`
                    if let Some(file_arg) = w.get(1) {
                        if !file_arg.starts_with('$') {
                            f.loaded_kq_files.insert(base_lower(file_arg));
                            if let Some(name) = w.get(2) {
                                if name != "@" && !name.starts_with('$') {
                                    f.spawned_names.insert(name.to_ascii_lowercase());
                                } else {
                                    f.spawned_names.insert(stem_lower(file_arg));
                                }
                            } else {
                                f.spawned_names.insert(stem_lower(file_arg));
                            }
                        }
                    }
                }
                "kqmonster::add" => {
                    if let Some(name) = w.get(2) {
                        if !name.starts_with('$') {
                            f.spawned_names.insert(name.to_ascii_lowercase());
                        }
                    }
                }
                "kqobject::setscript" => {
                    if let (Some(obj), Some(sc)) = (w.get(1), w.get(2)) {
                        if !obj.starts_with('$') && !sc.starts_with('$') {
                            f.set_scripts.push((obj.to_ascii_lowercase(), base_lower(sc)));
                        }
                    }
                }
                "kqmonster::speak" => {
                    if let Some(issuer) = w.get(1) {
                        if !is_special_target(issuer) {
                            f.object_refs.push(("speak", issuer.clone()));
                        }
                    }
                    if w.len() >= 9 {
                        if let Some(t) = parse_tuple_u8(&w[3..8]) {
                            f.speaks.push(t);
                        }
                    }
                }
                "kqmonster::testmessage" => {
                    if w.len() == 9 {
                        if let Some(t) = parse_tuple_4(&w[5..9]) {
                            f.test_messages.push((t.0, t.1, t.2, t.3, t.4, false));
                        }
                    } else if w.len() == 11 {
                        if let Some(t) = parse_tuple_u8(&w[6..11]) {
                            f.test_messages.push((t.0, t.1, t.2, t.3, t.4, true));
                        }
                    }
                }
                "sendevent" => {
                    if let Some(target) = w.get(2) {
                        if target == "$1" {
                            // self-event
                        } else if target.starts_with('$') {
                            f.has_dynamic_send_event = true;
                        } else if !is_special_target(target) {
                            f.send_event_targets.insert(target.to_ascii_lowercase());
                            f.handoff_targets.insert(target.clone());
                            f.object_refs.push(("sendEvent", target.clone()));
                        }
                        if w.get(3).is_some_and(|e| e.eq_ignore_ascii_case("KQAnimPlayEvent")) {
                            if let Some(mv) = w.get(4) {
                                if !mv.starts_with('$') {
                                    f.anim_play_events.push((target.clone(), mv.clone()));
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    f
}

fn is_special_target(name: &str) -> bool {
    let lc = name.to_ascii_lowercase();
    name.starts_with('$')
        || matches!(lc.as_str(), "connor" | "kqcamera" | "none" | "@" | "self" | "world")
}

fn is_self_or_special_target(name: &str) -> bool {
    name == "$1" || is_special_target(name)
}

fn lookup_anm<'a>(
    anm_file_lc: &str,
    world: &'a WorldData,
    common: &'a WorldData,
    global_anms: &'a BTreeMap<String, AnimSet>,
) -> Option<(&'a AnimSet, bool)> {
    if let Some(a) = world.anms.get(anm_file_lc) {
        return Some((a, true));
    }
    if let Some(a) = common.anms.get(anm_file_lc) {
        return Some((a, true));
    }
    global_anms.get(anm_file_lc).map(|a| (a, false))
}

fn find_connor_move<'a>(
    mv_lc: &str,
    connor: &ConnorLists,
    world: &'a WorldData,
    common: &'a WorldData,
    global_anms: &'a BTreeMap<String, AnimSet>,
) -> Option<&'a AnimMoveInfo> {
    if let Some((set, _)) = lookup_anm(&connor.base_anm, world, common, global_anms) {
        if let Some(info) = set.moves.get(mv_lc) {
            return Some(info);
        }
    }
    for anm in connor.short_anms.iter().chain(connor.long_anms.iter()) {
        if let Some((set, _)) = lookup_anm(anm, world, common, global_anms) {
            if let Some(info) = set.moves.get(mv_lc) {
                return Some(info);
            }
        }
    }
    None
}

fn audit_world(
    wd: &mut WorldData,
    common: &WorldData,
    connor: &ConnorLists,
    all_assets: &BTreeSet<String>,
    all_messages: &BTreeSet<(u16, u8, u8, u8, u8)>,
    global_anms: &BTreeMap<String, AnimSet>,
) -> (BTreeMap<String, ScriptFacts>, Vec<Finding>) {
    let known_scripts: BTreeSet<String> = wd.scripts.keys().cloned().collect();
    let mut facts_map: BTreeMap<String, ScriptFacts> = BTreeMap::new();
    for (lc, (orig, bytes)) in &wd.scripts {
        let text = bytes_to_text(bytes);
        let facts = scan_script(orig, &text, &known_scripts);
        facts_map.insert(lc.clone(), facts);
    }

    // Track `changeAnmFile <who> <anm>` per actor across scripts in this world.
    let mut world_actor_anms: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for f in facts_map.values() {
        for (who, anm, _) in &f.change_anms {
            if !anm.contains('$') {
                world_actor_anms.entry(who.to_ascii_lowercase()).or_default().insert(base_lower(anm));
            }
        }
    }

    // Collect script-spawned object names and `KQObject::setScript` overrides.
    let mut known_objects: BTreeSet<String> = wd.objects.keys().cloned().collect();
    let mut set_scripts = Vec::new();
    for f in facts_map.values() {
        for n in &f.spawned_names {
            known_objects.insert(n.clone());
        }
        set_scripts.extend(f.set_scripts.clone());
    }
    for (obj_lc, sc_lc) in set_scripts {
        wd.obj_script.entry(obj_lc.clone()).or_insert_with(|| sc_lc.clone());
        let class = wd.objects.get(&obj_lc).map(|(_, c)| c.clone()).unwrap_or_default();
        wd.script_owners.entry(sc_lc).or_default().push((obj_lc, class));
    }

    // Transitive unlock reachability: a script can release `handsOff` directly
    // or by calling/sending an event to another script that can.
    let mut can_unlock: BTreeSet<String> = facts_map
        .iter()
        .filter(|(_, f)| f.has_direct_exit())
        .map(|(k, _)| k.clone())
        .collect();
    loop {
        let mut changed = false;
        for (k, f) in &facts_map {
            if can_unlock.contains(k) {
                continue;
            }
            let reaches = f.script_calls.iter().any(|sc| can_unlock.contains(sc))
                || f.send_event_targets.iter().any(|obj| {
                    wd.obj_script.get(obj).is_some_and(|sc| can_unlock.contains(sc))
                })
                || f.loaded_kq_files.iter().any(|kq| {
                    wd.kq_script.get(kq).is_some_and(|sc| can_unlock.contains(sc))
                });
            if reaches {
                can_unlock.insert(k.clone());
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let mut findings = Vec::new();
    let has_msg = |t: (u16, u8, u8, u8, u8)| all_messages.contains(&t);
    let has_msg_prefix = |f_num: u16, n: u8, v: u8, c: u8| {
        all_messages.iter().any(|&(mf, mn, mv, mc, _)| {
            mf == f_num && mn == n && mv == v && mc == c
        })
    };

    for f in facts_map.values() {
        let world_name = wd.name.to_string();

        // 1. Unpaired handsOff 1
        if f.hands_off_on > 0 && !can_unlock.contains(&f.file_lc) {
            if f.has_dynamic_send_event {
                findings.push(Finding {
                    severity: Severity::Warn,
                    world: world_name.clone(),
                    script: f.file.clone(),
                    kind: "unpaired-handsOff",
                    detail: format!("handsOff 1 (x{}) with no local unlock, but sends event to dynamic target", f.hands_off_on),
                });
            } else {
                findings.push(Finding {
                    severity: Severity::High,
                    world: world_name.clone(),
                    script: f.file.clone(),
                    kind: "unpaired-handsOff",
                    detail: format!("handsOff 1 (x{}) with no handsOff 0, goworld, doCredits, killGame, Die, or unlocking hand-off", f.hands_off_on),
                });
            }
        }

        // Track actors with `getEndLoop ... 1` in this script, plus local `changeAnmFile` lists.
        let endloop_actors: BTreeSet<String> = f
            .endloop_on
            .iter()
            .map(|(who, _, _)| who.to_ascii_lowercase())
            .collect();
        let mut local_anms: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (who, anm, _) in &f.change_anms {
            if !anm.contains('$') {
                local_anms.entry(who.to_ascii_lowercase()).or_default().insert(base_lower(anm));
            }
        }

        // 2. Special animations & looping-under-getEndLoop
        for (who, items, after_semi) in &f.specials {
            let is_connor = who.eq_ignore_ascii_case("connor");
            if is_connor && *after_semi {
                findings.push(Finding {
                    severity: Severity::Warn,
                    world: world_name.clone(),
                    script: f.file.clone(),
                    kind: "semicolon-preload-risk",
                    detail: format!("KQMonster::setState Connor Special after ';' may be skipped by load.rs preload: {items}"),
                });
            }
            if is_connor && items.contains('$') {
                findings.push(Finding {
                    severity: Severity::Warn,
                    world: world_name.clone(),
                    script: f.file.clone(),
                    kind: "dynamic-special",
                    detail: format!("Connor Special contains variable item(s): {items}"),
                });
            }
            let who_lc = who.to_ascii_lowercase();
            let watched_by_endloop = endloop_actors.contains(&who_lc)
                || (who == "$1"
                    && wd.script_owners.get(&f.file_lc).is_some_and(|owners| {
                        owners.iter().any(|(n, _)| endloop_actors.contains(&n.to_ascii_lowercase()))
                    }));
            let recorded: std::cell::RefCell<Vec<(Option<String>, String)>> = Default::default();
            let resolve = |list: Option<&str>, mv: &str| -> Option<&'static str> {
                recorded.borrow_mut().push((list.map(str::to_string), mv.to_string()));
                Some("")
            };
            special_steps(items, &resolve);
            for (list, mv) in recorded.into_inner() {
                if mv.contains('$') || list.as_deref().is_some_and(|l| l.contains('$')) {
                    continue;
                }
                let mv_lc = mv.to_ascii_lowercase();
                if let Some(list_file) = list {
                    let anm_lc = base_lower(&list_file);
                    match lookup_anm(&anm_lc, wd, common, global_anms) {
                        None => {
                            findings.push(Finding {
                                severity: Severity::High,
                                world: world_name.clone(),
                                script: f.file.clone(),
                                kind: "missing-anm",
                                detail: format!("{who} Special references missing AnimList '{list_file}' (movement '{mv}')"),
                            });
                        }
                        Some((set, in_world_or_common)) => {
                            if !in_world_or_common {
                                findings.push(Finding {
                                    severity: Severity::Info,
                                    world: world_name.clone(),
                                    script: f.file.clone(),
                                    kind: "cross-world-anm",
                                    detail: format!("{who} Special uses '{list_file}' found only in another world"),
                                });
                            }
                            match set.moves.get(&mv_lc) {
                                None => {
                                    findings.push(Finding {
                                        severity: Severity::High,
                                        world: world_name.clone(),
                                        script: f.file.clone(),
                                        kind: "missing-movement",
                                        detail: format!("{who} Special asks for '{mv}' not found in '{list_file}'"),
                                    });
                                }
                                Some(info) if watched_by_endloop && info.repeat => {
                                    findings.push(Finding {
                                        severity: Severity::High,
                                        world: world_name.clone(),
                                        script: f.file.clone(),
                                        kind: "looping-under-endloop",
                                        detail: format!("{who} Special plays looping movement '{}/{}' while getEndLoop is set", list_file, info.orig_name),
                                    });
                                }
                                _ => {}
                            }
                        }
                    }
                } else if is_connor {
                    let alt_hit = local_anms.get("connor").and_then(|al| {
                        al.iter().find_map(|anm_lc| {
                            lookup_anm(anm_lc, wd, common, global_anms)
                                .and_then(|(s, _)| s.moves.get(&mv_lc))
                                .map(|info| (anm_lc.as_str(), info))
                        })
                    });
                    match alt_hit.map(|(_, i)| i).or_else(|| find_connor_move(&mv_lc, connor, wd, common, global_anms)) {
                        None => {
                            findings.push(Finding {
                                severity: Severity::High,
                                world: world_name.clone(),
                                script: f.file.clone(),
                                kind: "missing-movement",
                                detail: format!("Connor Special asks for '{mv}' not found in Conner.anm or weapon lists"),
                            });
                        }
                        Some(info) if watched_by_endloop && info.repeat => {
                            findings.push(Finding {
                                severity: Severity::High,
                                world: world_name.clone(),
                                script: f.file.clone(),
                                kind: "looping-under-endloop",
                                detail: format!("Connor Special plays looping movement '{}' while getEndLoop is set", info.orig_name),
                            });
                        }
                        _ => {}
                    }
                } else {
                    // Check the actor's own `.anm` plus any `changeAnmFile` `.anm`s for it in this world.
                    let mut candidate_anms: Vec<String> = Vec::new();
                    if let Some(a) = wd.obj_anm.get(&who_lc) {
                        candidate_anms.push(a.clone());
                    }
                    if let Some(set) = world_actor_anms.get(&who_lc) {
                        for a in set {
                            if !candidate_anms.contains(a) {
                                candidate_anms.push(a.clone());
                            }
                        }
                    }
                    if !candidate_anms.is_empty() {
                        let mut found_info: Option<(&str, &AnimMoveInfo)> = None;
                        for anm_lc in &candidate_anms {
                            if let Some((set, _)) = lookup_anm(anm_lc, wd, common, global_anms) {
                                if let Some(info) = set.moves.get(&mv_lc) {
                                    found_info = Some((anm_lc.as_str(), info));
                                    break;
                                }
                            }
                        }
                        match found_info {
                            None => {
                                findings.push(Finding {
                                    severity: Severity::High,
                                    world: world_name.clone(),
                                    script: f.file.clone(),
                                    kind: "missing-movement",
                                    detail: format!("{who} Special asks for '{mv}' not found in {}", candidate_anms.join(" / ")),
                                });
                            }
                            Some((anm_lc, info)) if watched_by_endloop && info.repeat => {
                                findings.push(Finding {
                                    severity: Severity::High,
                                    world: world_name.clone(),
                                    script: f.file.clone(),
                                    kind: "looping-under-endloop",
                                    detail: format!("{who} Special plays looping movement '{anm_lc}/{}' while getEndLoop is set", info.orig_name),
                                });
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        // 2b. `changeAnmFile`
        for (who, anm, after_semi) in &f.change_anms {
            if who.eq_ignore_ascii_case("connor") && *after_semi {
                findings.push(Finding {
                    severity: Severity::Warn,
                    world: world_name.clone(),
                    script: f.file.clone(),
                    kind: "semicolon-preload-risk",
                    detail: format!("KQMonster::changeAnmFile Connor after ';' may be skipped by load.rs preload: {anm}"),
                });
            }
            if anm.contains('$') {
                continue;
            }
            let anm_lc = base_lower(anm);
            if lookup_anm(&anm_lc, wd, common, global_anms).is_none() {
                findings.push(Finding {
                    severity: Severity::High,
                    world: world_name.clone(),
                    script: f.file.clone(),
                    kind: "missing-anm",
                    detail: format!("changeAnmFile for '{who}' references missing '{anm}'"),
                });
            }
        }

        // 2c. `KQConner::setDoMode <mode> <mv>`
        for (mode, mv) in &f.set_do_modes {
            let mv_lc = mv.to_ascii_lowercase();
            let lists: Vec<&String> = match mode.as_str() {
                "0" => connor.short_anms.iter().collect(),
                "1" => connor.long_anms.iter().collect(),
                "4" => vec![&connor.base_anm],
                _ => continue,
            };
            let found = lists.iter().any(|anm| {
                lookup_anm(anm, wd, common, global_anms).is_some_and(|(s, _)| s.moves.contains_key(&mv_lc))
            });
            if !found {
                findings.push(Finding {
                    severity: Severity::High,
                    world: world_name.clone(),
                    script: f.file.clone(),
                    kind: "missing-movement",
                    detail: format!("KQConner::setDoMode {mode} '{mv}' not found in mode's animation list(s)"),
                });
            }
        }

        // 2d. `loadAnim <name> <file>`
        for (name, file_arg) in &f.load_anims {
            if file_arg.contains('$') {
                continue;
            }
            let lc = base_lower(file_arg);
            if !wd.assets.contains(&lc) && !common.assets.contains(&lc) {
                let sev = if all_assets.contains(&lc) {
                    Severity::Info
                } else {
                    Severity::High
                };
                findings.push(Finding {
                    severity: sev,
                    world: world_name.clone(),
                    script: f.file.clone(),
                    kind: if sev == Severity::High { "missing-asset" } else { "cross-world-asset" },
                    detail: format!("loadAnim '{name}' references '{file_arg}'"),
                });
            }
        }

        // 3. `KQAnimPlayEvent` looping under `getEndLoop`
        for (who, mv) in &f.anim_play_events {
            let who_lc = who.to_ascii_lowercase();
            if !endloop_actors.contains(&who_lc) {
                continue;
            }
            if let Some(anm_lc) = wd.obj_anm.get(&who_lc) {
                if let Some((set, _)) = lookup_anm(anm_lc, wd, common, global_anms) {
                    if let Some(info) = set.moves.get(&mv.to_ascii_lowercase()) {
                        if info.repeat {
                            findings.push(Finding {
                                severity: Severity::High,
                                world: world_name.clone(),
                                script: f.file.clone(),
                                kind: "looping-under-endloop",
                                detail: format!("KQAnimPlayEvent '{}/{}' to '{who}' is looping while getEndLoop is set", anm_lc, info.orig_name),
                            });
                        }
                    }
                }
            }
        }

        // 4a. `getEndLoop <who> <listener> 1` -> does listener handle `Cue 300` (or `test $2 == Cue`)?
        for (who, listener, is_self) in &f.endloop_on {
            if *is_self {
                if !f.has_cue_300 && !f.has_cue_any {
                    findings.push(Finding {
                        severity: Severity::High,
                        world: world_name.clone(),
                        script: f.file.clone(),
                        kind: "missing-cue-300",
                        detail: format!("getEndLoop {who} $1 1, but this script has no Cue handler"),
                    });
                }
            } else if !listener.starts_with('$') {
                let l_lc = listener.to_ascii_lowercase();
                match wd.obj_script.get(&l_lc) {
                    Some(sc_lc) => {
                        if let Some(lf) = facts_map.get(sc_lc) {
                            if !lf.has_cue_300 && !lf.has_cue_any {
                                findings.push(Finding {
                                    severity: Severity::High,
                                    world: world_name.clone(),
                                    script: f.file.clone(),
                                    kind: "missing-cue-300",
                                    detail: format!("getEndLoop {who} {listener} 1, but '{}' has no Cue handler", lf.file),
                                });
                            }
                        }
                    }
                    None => {
                        findings.push(Finding {
                            severity: Severity::Warn,
                            world: world_name.clone(),
                            script: f.file.clone(),
                            kind: "unknown-endloop-listener",
                            detail: format!("getEndLoop {who} {listener} 1: listener object has no statically known script"),
                        });
                    }
                }
            }
        }

        // 4b. `KQMonster::speak` & `testMessage` tuple checks against `.MSG`
        if !all_messages.is_empty() {
            for &t in &f.speaks {
                if !has_msg(t) {
                    let sev = if f.has_state_change_notify || f.has_talk_complete {
                        Severity::High
                    } else {
                        Severity::Warn
                    };
                    findings.push(Finding {
                        severity: sev,
                        world: world_name.clone(),
                        script: f.file.clone(),
                        kind: "missing-msg",
                        detail: format!("speak tuple {} {} {} {} {} not found in .MSG files", t.0, t.1, t.2, t.3, t.4),
                    });
                }
            }
            for &(mf, mn, mv, mc, ms, has_seq) in &f.test_messages {
                let ok = if has_seq {
                    has_msg((mf, mn, mv, mc, ms))
                } else {
                    has_msg_prefix(mf, mn, mv, mc)
                };
                if !ok {
                    findings.push(Finding {
                        severity: Severity::Warn,
                        world: world_name.clone(),
                        script: f.file.clone(),
                        kind: "missing-testmessage-msg",
                        detail: if has_seq {
                            format!("testMessage tuple {mf} {mn} {mv} {mc} {ms} not found in .MSG files")
                        } else {
                            format!("testMessage prefix {mf} {mn} {mv} {mc} not found in .MSG files")
                        },
                    });
                }
            }
        }

        // 5. Missing static target objects
        let mut seen_missing = BTreeSet::new();
        for (cmd, target) in &f.object_refs {
            let t_lc = target.to_ascii_lowercase();
            if known_objects.contains(&t_lc) || !seen_missing.insert((*cmd, t_lc)) {
                continue;
            }
            let sev = if f.is_cutscene && matches!(*cmd, "getEndLoop" | "setState" | "changeAnmFile" | "sendEvent") {
                Severity::Warn
            } else {
                Severity::Info
            };
            findings.push(Finding {
                severity: sev,
                world: world_name.clone(),
                script: f.file.clone(),
                kind: "unknown-object",
                detail: format!("{cmd} targets '{target}' (not found in static .kq/monsters.kq/loadKQ/loadAnim names)"),
            });
        }
    }

    (facts_map, findings)
}

fn clean_item_name(raw: &str) -> &str {
    raw.strip_prefix("INVITEM_")
        .or_else(|| raw.strip_prefix("invitem_"))
        .unwrap_or(raw)
}

fn generate_world_manifest(
    wd: &WorldData,
    facts_map: &BTreeMap<String, ScriptFacts>,
) -> (String, usize, usize) {
    let mut out = format!("# === World: {} ===\n", wd.name);
    let mut runnable = 0usize;
    let mut manual = 0usize;

    for f in facts_map.values() {
        if f.hands_off_on == 0 {
            continue;
        }
        let sec_name = format!("{}_{}", wd.name, stem_lower(&f.file));
        let expect = if f.has_credits_or_kill {
            "credits"
        } else if f.has_goworld && f.hands_off_off == 0 {
            "goworld"
        } else if f.has_connor_die && f.hands_off_off == 0 {
            "death"
        } else {
            "unlock"
        };

        // 1. world.cs Begin
        if f.file_lc == "world.cs" && f.triggers.iter().any(|t| t.eq_ignore_ascii_case("Begin")) {
            out.push_str(&format!("[{sec_name}]\nworld = {}\nbegin = true\nexpect = {expect}\ntimeout = 90\n\n", wd.name));
            runnable += 1;
            continue;
        }

        // Gather known owners with positions.
        let owners = wd.script_owners.get(&f.file_lc).map(Vec::as_slice).unwrap_or(&[]);
        let has_on = f.triggers.iter().any(|t| t.eq_ignore_ascii_case("On"));
        let has_action = f.triggers.iter().any(|t| t.eq_ignore_ascii_case("ConnorAction"));
        let has_die = f.triggers.iter().any(|t| t.eq_ignore_ascii_case("Die"));

        // 2. Trap `On` trigger
        if has_on {
            if let Some((owner_name, _)) = owners
                .iter()
                .find(|(n, c)| c.eq_ignore_ascii_case("KQTrap") && wd.obj_pos.contains_key(&n.to_ascii_lowercase()))
            {
                let p = wd.obj_pos[&owner_name.to_ascii_lowercase()];
                out.push_str(&format!("[{sec_name}]\nworld = {}\n", wd.name));
                if p[2] <= -1.0 {
                    out.push_str(&format!("at = {:.0},{:.0},0\n", p[0], p[1]));
                } else {
                    out.push_str(&format!("cmd = 3: move Connor 0 {:.0} {:.0} {:.0} 0 0 0\n", p[0], p[1], p[2]));
                }
                out.push_str("hold = 5..12: 1,0,0\n");
                out.push_str(&format!("expect = {expect}\ntimeout = 60\n\n"));
                runnable += 1;
                continue;
            }
        }

        // 3. Clickable `ConnorAction` trigger
        if has_action {
            if let Some((owner_name, _)) = owners
                .iter()
                .find(|(n, _)| wd.obj_pos.contains_key(&n.to_ascii_lowercase()))
            {
                let key = owner_name.to_ascii_lowercase();
                let p = wd.obj_pos[&key];
                let item = wd
                    .obj_accepts
                    .get(&key)
                    .and_then(|v| v.first())
                    .or_else(|| f.checked_items.first());
                out.push_str(&format!("[{sec_name}]\nworld = {}\n", wd.name));
                if p[2] <= -1.0 {
                    out.push_str(&format!("at = {:.0},{:.0},0\n", p[0], p[1] - 500.0));
                } else {
                    out.push_str(&format!("cmd = 3: move Connor 0 {:.0} {:.0} {:.0} 0 0 0\n", p[0], p[1] - 500.0, p[2]));
                }
                if let Some(it) = item {
                    out.push_str(&format!("item = {}\n", clean_item_name(it)));
                }
                out.push_str(&format!("click = 6: {owner_name}\n"));
                out.push_str(&format!("expect = {expect}\ntimeout = 60\n\n"));
                runnable += 1;
                continue;
            }
        }

        // 4. Monster `Die` trigger
        if has_die {
            if let Some((owner_name, _)) = owners
                .iter()
                .find(|(n, c)| c.eq_ignore_ascii_case("KQMonster") && wd.obj_pos.contains_key(&n.to_ascii_lowercase()))
            {
                let p = wd.obj_pos[&owner_name.to_ascii_lowercase()];
                out.push_str(&format!("[{sec_name}]\nworld = {}\n", wd.name));
                if p[2] <= -1.0 {
                    out.push_str(&format!("at = {:.0},{:.0},0\n", p[0], p[1] - 600.0));
                } else {
                    out.push_str(&format!("cmd = 3: move Connor 0 {:.0} {:.0} {:.0} 0 0 0\n", p[0], p[1] - 600.0, p[2]));
                }
                out.push_str(&format!("cmd = 5: sendEvent 0 {owner_name} KQAttackEvent Connor 0 5000 1\n"));
                out.push_str(&format!("expect = {expect}\ntimeout = 60\n\n"));
                runnable += 1;
                continue;
            }
        }

        // 5. Fallback: manual trigger stub
        let trig = f.triggers.iter().cloned().collect::<Vec<_>>().join(", ");
        let own = owners.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ");
        out.push_str(&format!("# [{sec_name}] NEEDS_MANUAL_TRIGGER file={} expect={expect} triggers=[{trig}] owners=[{own}]\n", f.file));
        manual += 1;
    }
    out.push('\n');
    (out, runnable, manual)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_world() -> WorldData {
        WorldData { name: "TestWorld", ..Default::default() }
    }

    #[test]
    fn statement_splitting_tracks_semicolons_and_quotes() {
        let stmts = parse_statements("handsOff 1; KQMonster::setState Connor Special 'AnimList=a.anm,one' # comment; ignore");
        assert_eq!(stmts.len(), 2);
        assert!(!stmts[0].after_semicolon);
        assert_eq!(stmts[0].words, vec!["handsOff", "1"]);
        assert!(stmts[1].after_semicolon);
        assert_eq!(stmts[1].words, vec!["KQMonster::setState", "Connor", "Special", "AnimList=a.anm,one"]);
    }

    #[test]
    fn unpaired_hands_off_detection_and_exemptions() {
        let mut wd = empty_world();
        wd.scripts.insert("stuck.cs".into(), ("stuck.cs".into(), b"handsOff 1\n".to_vec()));
        wd.scripts.insert("paired.cs".into(), ("paired.cs".into(), b"handsOff 1\nhandsOff 0\n".to_vec()));
        wd.scripts.insert("portal.cs".into(), ("portal.cs".into(), b"handsOff 1\ngoworld Daventry\n".to_vec()));
        wd.scripts.insert("dies.cs".into(), ("dies.cs".into(), b"handsOff 1\nKQMonster::setState Connor Die\n".to_vec()));
        wd.scripts.insert("relay_a.cs".into(), ("relay_a.cs".into(), b"handsOff 1\nrelay_b.cs\n".to_vec()));
        wd.scripts.insert("relay_b.cs".into(), ("relay_b.cs".into(), b"handsOff 0\n".to_vec()));

        let (_, findings) = audit_world(&mut wd, &empty_world(), &ConnorLists::default(), &BTreeSet::new(), &BTreeSet::new(), &BTreeMap::new());
        let unpaired: Vec<_> = findings
            .iter()
            .filter(|f| f.kind == "unpaired-handsOff")
            .map(|f| f.script.as_str())
            .collect();
        assert_eq!(unpaired, vec!["stuck.cs"]);
    }

    #[test]
    fn special_anm_missing_movement_and_change_anm_checked() {
        let mut wd = empty_world();
        let mut set = AnimSet::default();
        set.moves.insert(
            "one".into(),
            AnimMoveInfo { orig_name: "one".into(), repeat: false, shape: "one.kqs".into() },
        );
        wd.anms.insert("cut.anm".into(), set);
        wd.scripts.insert(
            "scene.cs".into(),
            (
                "scene.cs".into(),
                b"handsOff 1\nKQMonster::setState Connor Special 'AnimList=cut.anm,AnimListOn,one,missing_mv'\nKQMonster::changeAnmFile Connor nope.anm\nhandsOff 0\n".to_vec(),
            ),
        );
        let (_, findings) = audit_world(&mut wd, &empty_world(), &ConnorLists::default(), &BTreeSet::new(), &BTreeSet::new(), &BTreeMap::new());
        assert!(findings.iter().any(|f| f.severity == Severity::High && f.kind == "missing-movement" && f.detail.contains("missing_mv")));
        assert!(findings.iter().any(|f| f.severity == Severity::High && f.kind == "missing-anm" && f.detail.contains("nope.anm")));
    }

    #[test]
    fn looping_movement_under_get_end_loop_flagged_high() {
        let mut wd = empty_world();
        let mut set = AnimSet::default();
        set.moves.insert(
            "idle".into(),
            AnimMoveInfo { orig_name: "idle".into(), repeat: true, shape: "idle.kqs".into() },
        );
        wd.anms.insert("cut.anm".into(), set);
        wd.scripts.insert(
            "loop.cs".into(),
            (
                "loop.cs".into(),
                b"if test $2 == Cue\n if test $3 == 300\n  handsOff 0\n endif\nendif\nhandsOff 1\ngetEndLoop Connor $1 1\nKQMonster::setState Connor Special 'AnimList=cut.anm,AnimListOn,idle'\n".to_vec(),
            ),
        );
        let (_, findings) = audit_world(&mut wd, &empty_world(), &ConnorLists::default(), &BTreeSet::new(), &BTreeSet::new(), &BTreeMap::new());
        assert!(findings.iter().any(|f| f.severity == Severity::High && f.kind == "looping-under-endloop" && f.detail.contains("idle")));
    }

    #[test]
    fn manifest_generation_handles_begin_trap_and_clickable_item() {
        let mut wd = WorldData { name: "Demo", ..Default::default() };
        wd.scripts.insert(
            "world.cs".into(),
            ("world.cs".into(), b"if test $2 == Begin\n handsOff 1\n handsOff 0\nendif\n".to_vec()),
        );
        wd.scripts.insert(
            "trap1.cs".into(),
            ("trap1.cs".into(), b"if test $2 == On\n handsOff 1\n handsOff 0\nendif\n".to_vec()),
        );
        wd.scripts.insert(
            "door1.cs".into(),
            ("door1.cs".into(), b"if test $2 == ConnorAction\n if test $4 == INVITEM_GoldKey\n  handsOff 1\n  handsOff 0\n endif\nendif\n".to_vec()),
        );
        wd.script_owners.insert("trap1.cs".into(), vec![("t1".into(), "KQTrap".into())]);
        wd.obj_pos.insert("t1".into(), [1000.0, 2000.0, 500.0]);
        wd.script_owners.insert("door1.cs".into(), vec![("d1".into(), "KQDoor".into())]);
        wd.obj_pos.insert("d1".into(), [3000.0, 4000.0, -1.0]);

        let (facts, _) = audit_world(&mut wd, &empty_world(), &ConnorLists::default(), &BTreeSet::new(), &BTreeSet::new(), &BTreeMap::new());
        let (text, runnable, manual) = generate_world_manifest(&wd, &facts);
        assert_eq!((runnable, manual), (3, 0));
        assert!(text.contains("begin = true"));
        assert!(text.contains("move Connor 0 1000 2000 500 0 0 0"));
        assert!(text.contains("item = GoldKey"));
        assert!(text.contains("click = 6: d1"));
    }
}
