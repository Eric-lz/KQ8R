use super::tests::active;
use super::*;
use crate::talk::Voice;
use kq8_data::msg::{Line, MessageFile, Talkers};

/// Made-up lines (never the game's): 63/1 and 55/1-2 Connor's.
fn with_book(a: &mut Active) {
    let line = |noun, seq, raw: &str| Line { tuple: Tuple::new(1000, noun, 0, 0, seq), talker: 4, raw: raw.into() };
    let file = MessageFile { kind: 0x0F, version: 5010, last_id: 0, lines: vec![line(63, 1, "Rip."), line(55, 1, "([#]) A."), line(55, 2, "B.")] };
    a.world.talk.book.add("data/Daventry/English", file, 1000);
    a.world.talk.book.talkers = Talkers::parse(b"(define CONNOR 4)\n");
    a.world.talk.voices = Some(Box::new(|folder, t| Some(Voice { path: format!("{folder}/{}", t.voice_name()), seconds: 0.4, mouths: vec![] })));
    a.scripts.vars.set("Options::Captions", "true".into());
}

/// The pattern of a book that waits for Connor's line (not a copy).
const LISTENER: &str = "if test $2 == Init\n KQMonster::stateChangeNotify $1 Connor\n KQMonster::stateChangeNotify Connor Connor\nelse if test $2 == ConnorAction\n KQMonster::speak Connor Connor 1000 63 0 0 1 1\nelse if test $2 == TalkComplete\n if eval KQMonster::testMessage $3 $4 $5 $6 $7 1000 63 0 0 1\n  set L::heard $3 $4 $5 $6 $7\n endif\nendif\nendif\nendif\n";

#[test]
fn talk_complete_reaches_the_notify_group_a_moment_later() {
    let mut a = active(LISTENER, &[]);
    with_book(&mut a);
    a.start();
    let door = a.world.doors[0].door.name.clone();
    a.scripts.call("door.cs", &[door.clone(), "ConnorAction".into()], &mut a.world);
    // 0.4 s = 6 updates: the line ends in update 6; the group hears it
    // through the queue, in that same update (Q119: delay 0 doesn't wait).
    for _ in 0..6 {
        a.update();
    }
    assert_eq!(a.scripts.vars.get("L::heard"), None);
    a.update();
    assert_eq!(a.scripts.vars.get("L::heard"), Some("1000 63 0 0 1"));
    let talk = a.world.take_talk_log().join("\n");
    assert!(talk.contains("Connor has no script (rule 13); notify group: ") && talk.contains("Connor: skipped (the issuer itself"), "{talk}");
    assert!(talk.contains(&format!("TalkComplete 1000 63 0 0 1 to {door} (sent by line #0 of Connor): its script ran")), "{talk}");
    // A different line: testMessage says 1, nothing set.
    a.scripts.vars.set("L::heard", "none".into());
    a.scripts.call("door.cs", &[door.clone(), "TalkComplete".into(), "1000".into(), "55".into(), "0".into(), "0".into(), "1".into()], &mut a.world);
    assert_eq!(a.scripts.vars.get("L::heard"), Some("none"));
    // Cleared: no longer hears.
    a.scripts.call("door.cs", &[], &mut a.world);
    let mut w = &mut a.world;
    w.state_change_notify(&["KQMonster::clearStateChangeNotify".into(), door.clone(), "Connor".into()], "t");
    w = &mut a.world;
    assert!(w.notify["connor"].iter().all(|r| !r.eq_ignore_ascii_case(&door)));
}

#[test]
fn connor_turns_to_the_listener_only_in_wait_or_move() {
    let mut a = active("", &[]);
    with_book(&mut a);
    let door = a.world.doors[0].door.name.clone();
    a.world.connor_at = Some([0.0, -3000.0, 0.0]);
    let speak = |to: &str| -> Vec<String> { ["KQMonster::speak", "Connor", to, "1000", "55", "0", "0", "1", "0"].iter().map(|s| s.to_string()).collect() };
    // Not in Wait or Move: queued at once, no turn.
    a.world.speak(&speak(&door), "t");
    assert!(a.world.requests.is_empty());
    a.update();
    assert!(a.world.talk.is_talking("Connor"));
    a.world.talk.clear("Connor", a.world.now());
    // In Wait or Move: the turn, the lines 0.5 s later; <last> 0 = 2.
    a.world.connor_can_turn = true;
    a.world.speak(&speak(&door), "t");
    assert!(matches!(&a.world.requests[..], [Request::ConnorAuto { auto, .. }] if auto.target == [0.0, 0.0] && auto.cue.is_none()));
    let log = a.world.take_talk_log().join("\n");
    assert!(log.contains("1000 55 0 0 1…2 waits 0.5 s"), "{log}");
    // Not a KQMonster: nothing.
    assert_eq!(a.world.speak(&["KQMonster::speak".into(), door.clone(), "Connor".into(), "0".into(), "0".into(), "0".into(), "1".into(), "1".into(), "1".into()], "t"), "1");
}

#[test]
fn options_captions_accepts_true_case_insensitively_and_one() {
    let mut a = active("", &[]);
    with_book(&mut a);
    let speak: Vec<String> = ["KQMonster::speak", "Connor", "Connor", "1000", "63", "0", "0", "1", "0"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    for (val, want) in [
        ("TRUE", true),
        ("true", true),
        ("1", true),
        ("FALSE", false),
        ("false", false),
        ("0", false),
    ] {
        a.scripts.vars.set("Options::Captions", val.into());
        assert_eq!(a.captions_enabled(), want, "val={val}");
        a.world.talk.clear("Connor", a.world.now());
        a.world.talk.events.clear();
        a.world.speak(&speak, "t");
        a.update();
        let shown = a.world.talk.events.iter().any(|e| {
            matches!(e, crate::talk::TalkEvent::Start { caption: Some(_), .. })
        });
        assert_eq!(shown, want, "caption event mismatch for val={val}");
    }
}

#[test]
fn test_message_takes_9_or_11_words() {
    let mut a = active("", &[]);
    let w = |s: &str| -> Vec<String> { s.split_whitespace().map(str::to_string).collect() };
    assert_eq!(a.world.test_message(&w("KQMonster::testMessage 1000 63 0 0 1 1000 63 0 0 1"), "t"), "0");
    assert_eq!(a.world.test_message(&w("KQMonster::testMessage 1000 63 0 0 1000 63 0 0"), "t"), "0");
    assert_eq!(a.world.test_message(&w("KQMonster::testMessage 1000 63 0 0 1 1000 63 0 0 2"), "t"), "1");
    // The file as 16 bits, the others as bytes.
    assert_eq!(a.world.test_message(&w("KQMonster::testMessage 66536 319 0 0 1000 63 0 0"), "t"), "0");
    assert_eq!(a.world.test_message(&w("KQMonster::testMessage 1 2 3"), "t"), "1");
}

#[test]
fn river_control_handles_empty_wrong_far_and_full_dip_on_both_sides() {
    let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], []);
    let itl = concat!(
        "[InventoryItemTypeList]\nnumItems=5\n",
        "item0=\tKQInventoryItemType\tINVITEM_BrokenShield\t4090\t0\t0\t0\t0\t0\t0\tQuestItem\tID\t0 0 0 1\tNoModeChange\t0\t0\tnone\ta\tb\ts.kqs\tc\t250\t256\n",
        "item1=\tKQInventoryItemType\tINVITEM_RustedBrokenShield\t4100\t0\t0\t0\t0\t0\t0\tQuestItem\tID\t0 0 0 1\tNoModeChange\t0\t0\tnone\ta\tb\ts.kqs\tc\t250\t256\n",
        "item2=\tKQInventoryItemType\tINVITEM_IronLock\t4150\t0\t0\t0\t0\t0\t0\tQuestItem\tID\t0 0 0 1\tNoModeChange\t0\t0\tnone\ta\tb\ts.kqs\tc\t250\t256\n",
        "item3=\tKQInventoryItemType\tINVITEM_RustedLock\t4490\t0\t0\t0\t0\t0\t0\tQuestItem\tID\t0 0 0 1\tNoModeChange\t0\t0\tnone\ta\tb\ts.kqs\tc\t250\t256\n",
        "item4=\tKQInventoryItemType\tINVITEM_SilverCoins\t4010\t0\t0\t0\t0\t0\t1\tMoney\tID\t0 0 0 1\tNoModeChange\t0\t0\tnone\ta\tb\ts.kqs\tc\t250\t256\n",
    );
    a.world.items = crate::item::Items::new(kq8_data::items::ItemTypes::parse(itl.as_bytes()).0, []);
    a.world.talk.book.add(
        "data/DeadCity/English",
        MessageFile {
            kind: 0x0F,
            version: 5010,
            last_id: 0,
            lines: vec![
                Line { tuple: Tuple::new(2000, 13, 14, 0, 1), talker: 4, raw: "River".into() },
                Line { tuple: Tuple::new(2000, 8, 7, 16, 1), talker: 4, raw: "([#]PONDERING) I wonder...".into() },
                Line { tuple: Tuple::new(2000, 8, 7, 16, 2), talker: 4, raw: "([#]TRIUMPHANT) Aha! It rusted!".into() },
            ],
        },
        2000,
    );
    a.world.talk.book.add(
        "GAME/ENGLISH",
        MessageFile {
            kind: 0x0F,
            version: 5010,
            last_id: 0,
            lines: vec![Line { tuple: Tuple::new(0, 0, 0, 14, 1), talker: 4, raw: "Not close enough.".into() }],
        },
        0,
    );
    a.world.talk.book.talkers = Talkers::parse(b"(define CONNOR 4)\n");
    a.world.talk.voices = Some(Box::new(|folder, t| Some(Voice { path: format!("{folder}/{}", t.voice_name()), seconds: 0.4, mouths: vec![] })));
    a.add_river_controls([
        RiverControl {
            name: "rivercn2".into(),
            placement: Placement::at([123125.0, 195000.0, 889.0]),
            min: [0.0, 0.0, -200.0],
            max: [75925.0, 8100.0, 10.0],
            stretch_dist: RIVER_REACH,
            accepts_inventory: Some("INVITEM_BrokenShield,INVITEM_IronLock".into()),
            rusted_one: false,
            gone: false,
        },
        RiverControl {
            name: "rivercn3".into(),
            placement: Placement::at([208975.0, 195000.0, 889.0]),
            min: [0.0, 0.0, -200.0],
            max: [75925.0, 7200.0, 10.0],
            stretch_dist: RIVER_REACH,
            accepts_inventory: Some("INVITEM_BrokenShield,INVITEM_IronLock".into()),
            rusted_one: false,
            gone: false,
        },
    ]);
    a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
    let shield_name = a.world.items.make("INVITEM_BrokenShield", 1, Place::Carried("Connor".into())).unwrap().name.clone();
    let lock_name = a.world.items.make("INVITEM_IronLock", 1, Place::Carried("Connor".into())).unwrap().name.clone();
    let coins_name = a.world.items.make("INVITEM_SilverCoins", 5, Place::Carried("Connor".into())).unwrap().name.clone();
    let shield = Item { object: shield_name.clone(), kind: "INVITEM_BrokenShield".into() };
    let lock = Item { object: lock_name.clone(), kind: "INVITEM_IronLock".into() };
    let coins = Item { object: coins_name, kind: "INVITEM_SilverCoins".into() };

    // Pickable box hit check (weapons.rs).
    let hits = a.world.box_hits([160000.0, 194000.0, 800.0], [0.0, 1.0, 0.0], CLICKABLE);
    assert!(hits.iter().any(|(n, ..)| n == "rivercn2"), "{hits:?}");

    // Wrong item: refused silently.
    assert_eq!(a.click("rivercn2", [160000.0, 194200.0, 889.0], 2350.0, Some(&coins)), ClickResult::Refused);
    assert!(!a.world.talk.is_talking("Connor"));

    // Distance exact 1,300 -> too far (0/0/14/1).
    assert_eq!(a.click("rivercn2", [160000.0, 193700.0, 889.0], 2350.0, Some(&shield)), ClickResult::TooFar);
    a.update();
    assert!(a.world.take_talk_log().join("\n").contains("0 0 0 14 1"));
    a.world.talk.clear("Connor", a.world.now());

    // Empty-handed -> 2000/13/14/0/1.
    assert_eq!(a.click("rivercn2", [160000.0, 194200.0, 889.0], 2350.0, None), ClickResult::Swallowed);
    a.update();
    let talk = a.world.take_talk_log().join("\n");
    assert!(talk.contains("2000 13 14 0 1"), "{talk}");
    a.world.talk.clear("Connor", a.world.now());

    // Accepted item within reach (< 1300) south of box (cy=194200 < locY=195000 -> face +1300).
    a.world.connor_at = Some([160000.0, 194200.0, 889.0]);
    assert_eq!(a.click("rivercn2", [160000.0, 194200.0, 889.0], 2350.0, Some(&shield)), ClickResult::RiverDip);
    // Update until part 1 ends (0.4 s = 7 updates).
    for _ in 0..8 {
        a.update();
    }
    let reqs = std::mem::take(&mut a.world.requests);
    assert!(reqs.iter().any(|r| matches!(r, Request::HandsOff { on: true, .. })), "{reqs:?}");
    assert!(reqs.iter().any(|r| matches!(r, Request::ConnorAuto { auto, .. } if auto.target == [160000.0, 194200.0 + 1300.0])), "{reqs:?}");
    assert!(reqs.iter().any(|r| matches!(r, Request::Move { who, position, turn, .. } if who == "KQCamera" && *position == [160200.0, 197900.0, 2289.0] && *turn == [-0.2, 0.0, 3.0])), "{reqs:?}");

    // 0.5 s later (8 updates) -> Special dipShield.
    for _ in 0..8 {
        a.update();
    }
    let reqs = std::mem::take(&mut a.world.requests);
    assert!(reqs.iter().any(|r| matches!(r, Request::ConnorSpecial { items, .. } if items == "AnimList=river.anm,away,AnimListOn,dipShield,AnimListOff,out")), "{reqs:?}");

    // 3.5 s after part 1 (53 total since part 1 end; 45 more) -> part 2, item swap, +2000 XP once (level 1 -> 2 with 1990 left).
    for _ in 0..45 {
        a.update();
    }
    assert_eq!(a.world.items.get(&shield_name).unwrap().place, Place::Gone);
    assert!(a.world.items.find("Connor", "INVITEM_RustedBrokenShield").is_some());
    let st = a.world.connor_stats.unwrap();
    assert_eq!((st.level, st.stats.0[4]), (2, 1990));
    assert!(a.world.river_controls[0].rusted_one);
    a.connor_movement_ended("out");
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::HandsOff { on: false, .. })));
    a.world.requests.clear();
    a.world.talk.clear("Connor", a.world.now());

    // Second dip in the same box with IronLock gives RustedLock and 0 extra XP.
    a.world.connor_at = Some([160000.0, 203500.0, 889.0]);
    assert_eq!(a.click("rivercn2", [160000.0, 203500.0, 889.0], 2350.0, Some(&lock)), ClickResult::RiverDip);
    for _ in 0..70 {
        a.update();
    }
    // North side of locY=195000 (cy=203500 >= 195000) faces -1300.
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorAuto { auto, .. } if auto.target == [160000.0, 203500.0 - 1300.0])));
    assert_eq!(a.world.items.get(&lock_name).unwrap().place, Place::Gone);
    assert!(a.world.items.find("Connor", "INVITEM_RustedLock").is_some());
    let st2 = a.world.connor_stats.unwrap();
    assert_eq!((st2.level, st2.stats.0[4]), (2, 1990), "second dip on same box gives 0 extra XP");
    a.connor_movement_ended("out");
    assert_eq!(a.world.rusted_rivers(), vec!["rivercn2".to_string()]);
}

#[test]
fn get_connor_flag_mouse_action_select_screen_and_loading_hints() {
    let mut a = active("", &[]);
    let w = &mut a.world;
    let words = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();

    // All seven Connor flags round-trip case-insensitively.
    for flag in WorldState::CONNOR_FLAGS {
        let lower = flag.to_ascii_lowercase();
        assert_eq!(w.world_command(&words(&format!("getConnorFlag {lower}")), "t"), Some("0".into()));
        assert_eq!(w.world_command(&words(&format!("setConnorFlag {lower} 1")), "t"), Some("0".into()));
        assert_eq!(w.world_command(&words(&format!("getConnorFlag {flag}")), "t"), Some("1".into()));
    }
    assert!(w.connor_in_temple4);
    assert_eq!(w.world_command(&words("getConnorFlag UnknownFlag"), "t"), Some("0".into()));
    assert_eq!(w.world_command(&words("getConnorFlag"), "t"), Some("0".into()));
    assert_eq!(w.world_command(&words("getConnorFlag MetGirlInDC extra"), "t"), Some("0".into()));

    // mouseAction ignores OS warp, hides Top panel only when y > 60, and tolerates bad arg counts.
    assert_eq!(w.world_command(&words("mouseAction 0 100 60 0"), "t"), Some("0".into()));
    assert!(w.gui_orders.is_empty());
    assert_eq!(w.world_command(&words("mouseAction 0 0 480 0"), "t"), Some("0".into()));
    assert!(matches!(
        w.gui_orders.as_slice(),
        [GuiOrder::Set { group: crate::panels::Group::Top, on: false, .. }]
    ));
    assert_eq!(w.world_command(&words("mouseAction 0 0"), "t"), Some("0".into()));

    // selectScreen accepts 0..=8 and ignores out-of-range / non-numeric inputs safely.
    for id in 0..=8 {
        assert_eq!(w.world_command(&words(&format!("KQGame::selectScreen {id}")), "t"), Some("0".into()));
    }
    assert_eq!(w.world_command(&words("KQGame::selectScreen 9"), "t"), Some("0".into()));
    assert_eq!(w.world_command(&words("KQGame::selectScreen bad"), "t"), Some("0".into()));

    // All 14 loading/cache/world-start commands return Some("0").
    for cmd in [
        "preloadShape hero.dts",
        "preloadResource foo",
        "KQObject::preloadResources obj",
        "purgeResource foo",
        "purgeResources",
        "lockShape hero.dts",
        "lockInterior 1",
        "KQGame::letCatchUp 100",
        "activatePersistMgr 1",
        "setLoadProgress 50",
        "blackOut 1",
        "loadPalette game.ppl",
        "newSky sky.bmp",
        "resetHazeColor",
    ] {
        assert_eq!(w.world_command(&words(cmd), "t"), Some("0".into()), "{cmd}");
    }
}

#[test]
fn allow_shadows_toggles_state_and_queues_request() {
    let mut a = active("", &[]);
    let w = &mut a.world;
    let words = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
    assert!(w.allow_shadows);

    assert_eq!(w.world_command(&words("allowShadows 0"), "t"), Some("0".into()));
    assert!(!w.allow_shadows);
    assert!(matches!(w.requests.pop(), Some(Request::AllowShadows { allow: false, .. })));

    assert_eq!(w.world_command(&words("allowShadows 1"), "t"), Some("0".into()));
    assert!(w.allow_shadows);
    assert!(matches!(w.requests.pop(), Some(Request::AllowShadows { allow: true, .. })));

    // Usage without number leaves setting untouched and emits no request.
    assert_eq!(w.world_command(&words("allowShadows"), "t"), Some("0".into()));
    assert!(w.allow_shadows);
    assert!(w.requests.is_empty());
}

#[test]
fn play_movie_queues_unskippable_request() {
    let mut a = active("", &[]);
    let w = &mut a.world;
    let words = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
    assert_eq!(w.world_command(&words("playMovie W32mdl_1.dll"), "t"), Some("1".into()));
    assert_eq!(w.movie_requests, vec![("W32mdl_1.dll".to_string(), false)]);
}

#[test]
fn load_anim_spawns_kq_anim_once_for_shape_and_anm_forms() {
    let script = "if test $2 == Trigger\n loadAnim @ swmpgas.kqs 0.0 1.0 0 0 100 200 -1\n setDeleteWhenDone $ObjectName 1\n move $ObjectName 3 0 0 1000\nendif\n";
    let mut a = Active::new(
        Vars::default(),
        vec![],
        vec![],
        ["Connor".to_string()],
        [("trigger.cs".to_string(), script.as_bytes().to_vec())],
    );
    a.world.heights = Some(Box::new(|x, y, floor| Some(if floor { x + y + 50.0 } else { 999.0 })));

    assert!(a.run_script("trigger.cs", &["obj".into(), "Trigger".into()]));
    let obj_name = a.scripts.vars.get("ObjectName").unwrap().to_string();
    assert_eq!(obj_name, "NoName0");
    let idx = a.world.anims.iter().position(|o| o.player.name == "NoName0").expect("KQAnimOnce in anims");
    assert!(a.world.anims[idx].player.once);
    assert!(a.world.anims[idx].player.delete_when_done);
    // z = -1 snapped to floor (100 + 200 + 50 = 350), then moved +1000 -> 1350.
    assert_eq!(a.world.anims[idx].player.base.position, [100.0, 200.0, 1350.0]);
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::Spawn { file, name, .. } if file == "swmpgas.kqs" && name == "NoName0")));

    // Runs to completion and auto-deletes when movement finishes.
    for _ in 0..25 {
        a.update();
    }
    assert!(a.world.anims[idx].gone && a.world.is_deleted("NoName0"));

    // .anm form & bad argument count checks.
    let words = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
    let template_player = crate::named_anim::tests::still_then_open("tpl");
    a.world.set_templates([("demo.anm".to_string(), Template {
        name: "tpl".into(),
        script: None,
        placement: Placement::at([0.0; 3]),
        kind: TemplateKind::Anim { player: Box::new(template_player), click: None },
        dithered: 0,
        class: "KQAnimOnce".into(),
    })]);
    assert_eq!(a.world.world_command(&words("loadAnim anm1 demo.anm open 10 20 30"), "t"), Some("0".into()));
    let anm_idx = a.world.anims.iter().position(|o| o.player.name == "anm1").unwrap();
    assert_eq!(a.world.anims[anm_idx].player.current_name, "open");
    assert_eq!(a.world.anims[anm_idx].player.base.position, [10.0, 20.0, 30.0]);
    assert_eq!(a.world.world_command(&words("loadAnim bad swmpgas.kqs 0 1"), "t"), Some("1".into()));
    assert_eq!(a.world.world_command(&words("loadAnim bad bad.txt a b"), "t"), Some("1".into()));
}

#[test]
fn load_anim_shape_reports_filename_on_cue_300_and_moving_character_triggers_trap() {
    use crate::trap::TrapSettings;
    let vortrap_cs = "if test $2 == On\n set V::on $3\n if test $3 == Connor\n  loadAnim csuck1 c_suck1.kqs 0 1 0 0 0 0 0\n  setDeleteWhenDone csuck1 1\n  getEndLoop csuck1 $1 1\n endif\nelse if test $2 == Cue\n if test $3 == 300\n  set V::ended $5\n endif\nendif\nendif\n";
    let mut a = Active::new(
        Vars::default(),
        vec![],
        vec![],
        ["Connor".to_string()],
        [("vortrap.cs".to_string(), vortrap_cs.as_bytes().to_vec())],
    );
    let trap_s = TrapSettings {
        name: "vortexTrap".into(),
        position: [0.0, 0.0, 0.0],
        rotation: crate::trap::IDENTITY_ROTATION,
        min: [-500.0, -500.0, -500.0],
        max: [500.0, 500.0, 500.0],
        script: Some("vortrap.cs".into()),
        mask: 6,
        trap_type: 0,
        inner_percent: None,
        lookup_call: false,
        spirit_damage: None,
    };
    a.add_traps([Trap::new(trap_s)]);

    // 1. Connor enters vortexTrap -> spawns csuck1 (c_suck1.kqs) -> Cue 300 receives "c_suck1.kqs" and deletes csuck1.
    let balls = crate::collide::BallStack::from_box([-200.0, -200.0, 0.0], [200.0, 200.0, 1300.0]);
    let v = Visitor { name: "Connor", collision_type: CONNOR_TYPE, from: [0.0; 3], position: [0.0; 3], min: [-200.0, -200.0, 0.0], max: [200.0, 200.0, 1300.0], balls: &balls };
    let calls = a.connor_moved(&v);
    assert!(calls.iter().any(|c| c == "vortexTrap On Connor"), "{calls:?}");
    assert_eq!(a.scripts.vars.get("V::on"), Some("Connor"));
    let cidx = a.world.anims.iter().position(|o| o.player.name == "csuck1").expect("csuck1 spawned");
    assert_eq!(a.world.anims[cidx].player.current_name, "Stop");
    assert_eq!(a.world.anims[cidx].player.movement().unwrap().shape, "c_suck1.kqs");
    for _ in 0..25 {
        a.update();
    }
    assert_eq!(a.scripts.vars.get("V::ended"), Some("c_suck1.kqs"));
    assert!(a.world.anims[cidx].gone && a.world.is_deleted("csuck1"));

    // 1b. KQAnimOnce with a movement name different from its shape filename
    // (e.g. `.anm` / `.kq`) still reports the `.kqs`/`.dts` shape filename on Cue 300 (Q215).
    let mut b_once = Active::new(
        Vars::default(),
        vec![],
        vec![],
        ["Connor".to_string()],
        [("vortrap.cs".to_string(), "if test $2 == Cue\n if test $3 == 300\n  set V::ended $5\n endif\nendif\n".as_bytes().to_vec())],
    );
    let mut burst_player = NamedAnimPlayer::new(
        "burstobj",
        vec![crate::door::DoorMovement {
            name: "burst".into(),
            shape: "brl_xpl.kqs".into(),
            start: 0.0,
            speed: 1.0,
            repeat: false,
            cut_short: false,
            play_time: 0.2,
            frame_steps: vec![crate::door::identity(); 4],
            first_in_file: true,
            frame_parts: Vec::new(),
            cues: Vec::new(),
            transitions: Vec::new(),
        }],
        0,
        Placement::at([0.0; 3]),
    );
    burst_player.once = true;
    burst_player.delete_when_done = true;
    b_once.world.known.insert("burstobj".into());
    b_once.world.known.insert("vortextrap".into());
    b_once.world.traps.push(Trap::new(TrapSettings {
        name: "vortexTrap".into(),
        position: [0.0; 3],
        rotation: crate::trap::IDENTITY_ROTATION,
        min: [-1.0; 3],
        max: [1.0; 3],
        script: Some("vortrap.cs".into()),
        mask: 0,
        trap_type: 0,
        inner_percent: None,
        lookup_call: false,
        spirit_damage: None,
    }));
    b_once.add_anims([AnimObject {
        player: burst_player,
        script: None,
        gone: false,
        character: None,
        translucency: None,
        boulder: None,
        lava_tile: None,
        push_tile: None,
    }]);
    assert_eq!(b_once.test_command("getEndLoop burstobj vortexTrap 1", "t").as_deref(), Some("0"));
    for _ in 0..8 {
        b_once.update();
    }
    assert_eq!(b_once.scripts.vars.get("V::ended"), Some("brl_xpl.kqs"));

    // 2. Moving character (LucEnd, type 0x4042) sweeping into a mask-6 trap fires On LucEnd.
    let mut b = Active::new(
        Vars::default(),
        vec![],
        vec![],
        ["Connor".to_string()],
        [("vortrap.cs".to_string(), vortrap_cs.as_bytes().to_vec())],
    );
    b.add_traps([Trap::new(TrapSettings {
        name: "vortexTrap".into(),
        position: [0.0, 0.0, 0.0],
        rotation: crate::trap::IDENTITY_ROTATION,
        min: [-500.0, -500.0, -500.0],
        max: [500.0, 500.0, 500.0],
        script: Some("vortrap.cs".into()),
        mask: 6,
        trap_type: 0,
        inner_percent: None,
        lookup_call: false,
        spirit_damage: None,
    })]);
    let mut ch = crate::character::Character::new(false, 0x20, 0.0, false, false, true, 0);
    ch.collision_type = 0x4042;
    ch.collision_mask = 0x281f;
    ch.bounds = Some(([-330.0, -380.0, 0.0], [430.0, 310.0, 1570.0]));
    ch.mover = Some(Box::new(crate::connor_mover::Mover::character([0.0, 1000.0, 0.0], true, [-330.0, -380.0, 0.0], [430.0, 310.0, 1570.0], (0x4042, 0x281f), (325.0, 325.0), -1)));
    ch.in_range = true;
    ch.state = crate::character::State::Wait;
    ch.walk.step = [0.0, -800.0, 0.0];
    let p = NamedAnimPlayer::new(
        "LucEnd",
        vec![crate::door::DoorMovement {
            name: "stop".into(),
            shape: String::new(),
            start: 0.0,
            speed: 1.0,
            repeat: true,
            cut_short: true,
            play_time: 1.0,
            frame_steps: vec![crate::door::identity(); 15],
            first_in_file: true,
            frame_parts: Vec::new(),
            cues: Vec::new(),
            transitions: Vec::new(),
        }],
        0,
        Placement::at([0.0, 1000.0, 0.0]),
    );
    b.world.known.insert("lucend".into());
    b.world.characters_solid.insert("lucend".into());
    b.world.anims.push(AnimObject { player: p, script: None, gone: false, character: Some(Box::new(ch)), translucency: None, boulder: None, lava_tile: None, push_tile: None });
    struct Flat;
    impl crate::connor_mover::GroundLookup for Flat {
        fn ground(&self, _x: f32, _y: f32) -> Option<(f32, [f32; 3])> {
            Some((0.0, [0.0, 0.0, 1.0]))
        }
    }
    b.world.characters_gravity(&Flat, &[], &[]);
    b.characters_after_gravity();
    assert_eq!(b.scripts.vars.get("V::on"), Some("LucEnd"));
}

#[test]
fn camera_shake_parses_six_words_and_checks_usage() {
    let mut a = active("", &[]);
    let w = &mut a.world;
    let words = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
    assert_eq!(w.world_command(&words("KQCamera::shake 2 .02 2 .03 5"), "t"), Some("0".into()));
    assert!(matches!(
        w.requests.as_slice(),
        [Request::CamShake { seconds, x_max, x_period, z_max, z_period, .. }]
            if (*seconds - 2.0).abs() < 1e-6 && (*x_max - 0.02).abs() < 1e-6 && (*x_period - 2.0).abs() < 1e-6 && (*z_max - 0.03).abs() < 1e-6 && (*z_period - 5.0).abs() < 1e-6
    ));
    w.requests.clear();
    assert_eq!(w.world_command(&words("KQCamera::shake 2 .02"), "t"), Some("0".into()));
    assert!(w.requests.is_empty());
    assert!(w.log.iter().any(|l| l.contains("usage: KQCamera::shake")));
}

#[test]
fn hazer_zone_ramps_haze_on_move_and_restores_on_exit_and_delete() {
    let mut a = active("", &[]);
    a.world.current_haze_distance = 9_000.0;
    a.add_hazers([crate::hazer::Hazer::new("litehaze", [96_069.0, 168_737.0, 13_890.0], 15_000.0, 3_000.0, 2.0, 4)]);
    assert!(a.world.place_of("litehaze").is_some());

    let balls = crate::collide::BallStack::from_box([-200.0, -200.0, 0.0], [200.0, 200.0, 1300.0]);
    let visit = |pos: [f32; 3]| Visitor {
        name: "Connor",
        collision_type: CONNOR_TYPE,
        from: pos,
        position: pos,
        min: [-200.0, -200.0, 0.0],
        max: [200.0, 200.0, 1300.0],
        balls: &balls,
    };

    // Enter inner zone -> 18,000 (not quiet).
    a.connor_moved(&visit([96_069.0, 168_737.0, 13_890.0]));
    assert!((a.world.current_haze_distance - 18_000.0).abs() < 1e-3);
    assert!(matches!(a.world.requests.pop(), Some(Request::SetHaze { haze, quiet: false, .. }) if (haze - 18_000.0).abs() < 1e-3));

    // Midpoint d = 9,000 -> 13,500 (quiet ramp update).
    a.connor_moved(&visit([96_069.0, 177_737.0, 13_890.0]));
    assert!((a.world.current_haze_distance - 13_500.0).abs() < 1e-3);
    assert!(matches!(a.world.requests.pop(), Some(Request::SetHaze { haze, quiet: true, .. }) if (haze - 13_500.0).abs() < 1e-3));

    // Exit cube -> restores 9,000 (not quiet).
    a.connor_placed(&visit([96_069.0, 190_000.0, 13_890.0]));
    assert!((a.world.current_haze_distance - 9_000.0).abs() < 1e-3);
    assert!(matches!(a.world.requests.pop(), Some(Request::SetHaze { haze, quiet: false, .. }) if (haze - 9_000.0).abs() < 1e-3));

    // Re-enter then deleteObject restores origHazeEdge = 9,000 (not quiet).
    a.connor_moved(&visit([96_069.0, 168_737.0, 13_890.0]));
    a.world.requests.clear();
    let words = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
    assert_eq!(a.world.world_command(&words("deleteObject litehaze"), "t"), Some("0".into()));
    assert!((a.world.current_haze_distance - 9_000.0).abs() < 1e-3);
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::SetHaze { haze, quiet: false, .. } if (*haze - 9_000.0).abs() < 1e-3)));
}

#[test]
fn do_popup_not_starting_help_and_stop_help() {
    let mut a = active("", &[]);
    let words = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
    assert_eq!(a.world.world_command(&words("notStartingHelp 1"), "t"), Some("0".into()));
    assert_eq!(a.world.help.not_starting_help, 1);
    assert_eq!(a.world.world_command(&words("doPopup 133"), "t"), Some("0".into()));
    for _ in 0..40 {
        if a.world.now() >= 1.55 {
            break;
        }
        a.update();
    }
    assert!(a.world.now() >= 1.5);
    a.tick_help(false, true);
    assert!(!a.world.help_open());

    assert_eq!(a.world.world_command(&words("notStartingHelp 0"), "t"), Some("0".into()));
    assert_eq!(a.world.world_command(&words("doPopup 133"), "t"), Some("0".into()));
    let due = a.world.now() + 1.55;
    for _ in 0..40 {
        if a.world.now() >= due {
            break;
        }
        a.update();
    }
    a.tick_help(false, true);
    assert_eq!(a.world.help.open, Some(crate::help::HelpPopup::Normal { text_number: 133, show_checkbox: true }));

    assert_eq!(a.world.world_command(&words("stopHelp"), "t"), Some("0".into()));
    assert_eq!(a.world.help.tip_bits, crate::help::STOP_HELP_MASK);
}

#[test]
fn cue_500_launches_object_projectile_falls_through_to_script_and_runs_die_script() {
    struct FlatFloor;
    impl crate::connor_mover::GroundLookup for FlatFloor {
        fn ground(&self, _x: f32, _y: f32) -> Option<(f32, [f32; 3])> {
            Some((0.0, [0.0, 0.0, 1.0]))
        }
    }
    let mut a = active("", &[]);
    let proj = kq8_data::characters::ProjectileKeys::from_section(
        &kq8_data::kq_text::parse(b"[Fire]\nclassType=KQProjectile\nshapeName=swmpfrbl.kqs\nvelocity=9000\nmaxDistance=3000\nweaponType=2\nmustReact=1\nscript=swmpfrbl.cs\n")[0],
    )
    .unwrap();
    a.world.projectiles.insert("prfire2.kq".into(), proj);
    a.world.sources.insert(
        "totem.cs".into(),
        b"if test $2 == Cue\n set T::Cue $3 $4\n if test $3 == 500\n  sendEvent 1 $1 KQCueEvent 500 0\n endif\nendif\n".to_vec(),
    );
    a.world.sources.insert(
        "swmpfrbl.cs".into(),
        b"if test $2 == Die\n KQObject::getLoc $1\n set B::Died $1 $3 $KQObject::loc\nendif\n".to_vec(),
    );
    let rot = kq8_data::objects::rotation([0.0, 0.0, std::f32::consts::FRAC_PI_2]);
    let placement = Placement { position: [1000.0, 2000.0, 500.0], rotation: rot };
    let mut c = Clickable::plain("totem.01", "KQObject", [-100.0; 3], [100.0; 3], placement, 0x1);
    c.script = Some("totem.cs".into());
    a.world.clickables.push(c);
    a.world.known.insert("totem.01".into());
    a.world.object_launchers.insert(
        "totem.01".into(),
        crate::fight::ObjectLauncher {
            name: "totem.01".into(),
            projectile_file: "PRfire2.kq".into(),
            base: placement,
            // shootOffset rotates with dirZ = +pi/2: local (0, -100, 1075) -> (+100, 0, 1075).
            shoot_offset: [0.0, -100.0, 1075.0],
            // relAimPoint stays unrotated in world axes (+X).
            rel_aim_point: [1000.0, 0.0, 0.0],
            damage: crate::fight::DEFAULT_OBJ_PROJ_DAMAGE,
        },
    );
    a.world.connor_stats = Some(crate::stats::ConnorStats { stats: Stats([100, 10, 5, 0, 0]), level: 5 });
    a.world.connor_at = Some([1900.0, 2000.0, 1000.0]);

    // Cue 500 0: launches projectile (default objProjDamage = 20, Fire, mustReact = true) THEN falls through to totem.cs Cue 500 0.
    a.test_command("sendEvent 0 totem.01 KQCueEvent 500 0", "test");
    a.update();
    assert_eq!(a.scripts.vars.get("T::Cue"), Some("500 0"), "Cue 500 must fall through to script (Q200 a)");
    assert_eq!(a.world.bolts.len(), 1);
    let b = &a.world.bolts[0];
    assert!((b.position[0] - 1100.0).abs() < 1e-2 && (b.position[1] - 2000.0).abs() < 1e-2 && (b.position[2] - 1575.0).abs() < 1e-2, "{:?}", b.position);
    assert!((b.direction[0] - 1.0).abs() < 1e-4 && b.direction[1].abs() < 1e-4 && b.direction[2].abs() < 1e-4, "{:?}", b.direction);
    assert_eq!((b.damage, b.kind, b.must_react), (20, crate::fight::HitKind::Fire, true));

    // Step bolt into Connor -> hits Connor with forced reaction and triggers swmpfrbl.cs Die Normal with bolt1 pos at contact.
    a.world.requests.clear();
    a.world.bolts_step(&FlatFloor, &[], &[]);
    a.world.bolts_step(&FlatFloor, &[], &[]);
    assert!(a.world.connor_stats.unwrap().stats.0[0] < 100);
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorHurt { roll_over: true, .. })), "mustReact=1 forces Connor flinch");
    a.drain_bolt_die_calls();
    let died = a.scripts.vars.get("B::Died").expect("swmpfrbl.cs Die Normal must run").to_string();
    assert!(died.starts_with("bolt1 Normal 1700 2000 1575 ") && died.split_whitespace().count() == 8, "{died}");

    // Explicit n2 in 1..=99_999 overrides objProjDamage; 1 s repeat from totem.cs uses default 20.
    a.test_command("sendEvent 0 totem.01 KQCueEvent 500 75", "test");
    a.update();
    assert_eq!(a.world.bolts[0].damage, 75);
    a.world.bolts.clear();
    a.world.connor_at = None;
    for _ in 0..14 {
        a.update();
    }
    assert_eq!(a.world.bolts.len(), 1, "totem.cs rescheduled KQCueEvent 500 after 1 s");
    assert_eq!(a.world.bolts[0].damage, 20);
    // Step past maxDistance (3000) -> Die Normal still runs with final bolt pos.
    a.scripts.vars.set("B::Died", String::new());
    for _ in 0..8 {
        a.world.bolts_step(&FlatFloor, &[], &[]);
    }
    a.drain_bolt_die_calls();
    assert!(a.scripts.vars.get("B::Died").is_some_and(|s| s.contains(" Normal ")), "{:?}", a.scripts.vars.get("B::Died"));
}

#[test]
fn projectile_hit_on_building_plays_default_sword_with_cooldown_and_floor_stays_silent() {
    use kq8_data::building::{BspChild, BspNode};
    struct FlatFloor;
    impl crate::connor_mover::GroundLookup for FlatFloor {
        fn ground(&self, _x: f32, _y: f32) -> Option<(f32, [f32; 3])> {
            Some((0.0, [0.0, 0.0, 1.0]))
        }
    }
    let mut a = active("", &[]);
    let proj = kq8_data::characters::ProjectileKeys::from_section(
        &kq8_data::kq_text::parse(b"[Fire]\nclassType=KQProjectile\nvelocity=9000\nmaxDistance=21000\nweaponType=2\n")[0],
    )
    .unwrap();
    let origin = [65_536.0, 98_304.0, 16_000.0];
    let placement = Placement::at(origin);
    let collider = crate::collide::BuildingCollider::from_parts(
        "fiengate1",
        vec![
            BspNode { plane: 0, front: BspChild::Leaf(0), back: BspChild::Node(1) },
            BspNode { plane: 1, front: BspChild::Leaf(1), back: BspChild::Leaf(2) },
        ],
        vec![false, false, true],
        vec![([0.0, 1.0, 0.0], 0.0), ([0.0, -1.0, 0.0], -100.0)],
        ([-5000.0, -100.0, 0.0], [5000.0, 0.0, 3000.0]),
        placement,
    );
    a.add_buildings([ActiveBuilding {
        name: "fiengate1".into(),
        collision_type: 0x28,
        script: None,
        accepts_inventory: None,
        accept_all_items: false,
        too_far_away_action: 1,
        do_not_point_at: false,
        bounds: collider.bounds,
        placement,
    }]);

    // Hit #1 at clock = 0.0: plays default sword.aud as placed one-shot (5,000 / 25,000, group 0) at origin.
    a.world.launch_bolt("totem.01", "PRfire2.kq", &proj, [65_536.0, 98_500.0, 16_500.0], [65_536.0, 98_000.0, 16_500.0], 20, "test");
    a.world.bolts_step(&FlatFloor, &[collider.clone()], &[]);
    assert_eq!(a.world.sounds.len(), 1, "{:?}", a.world.sounds);
    assert_eq!(a.world.sounds[0].name, crate::fight::DEFAULT_OUCH);
    assert_eq!(a.world.sounds[0].group, crate::sound::GROUP_EFFECTS);
    assert!(!a.world.sounds[0].looping);
    assert_eq!(
        a.world.sounds[0].placed,
        Some(crate::sound::Placed { position: origin, min: crate::sound::ONE_SHOT_MIN, max: crate::sound::ONE_SHOT_MAX })
    );

    // Hit #2 within 1.0 s cooldown -> suppressed.
    a.world.sounds.clear();
    a.update();
    a.world.launch_bolt("totem.02", "PRfire2.kq", &proj, [65_536.0, 98_500.0, 16_500.0], [65_536.0, 98_000.0, 16_500.0], 20, "test");
    a.world.bolts_step(&FlatFloor, &[collider.clone()], &[]);
    assert!(a.world.sounds.is_empty(), "cooldown must suppress within 1.0 s: {:?}", a.world.sounds);

    // Advance past 1.0 s -> Hit #3 plays sword.aud again.
    for _ in 0..15 {
        a.update();
    }
    a.world.sounds.clear();
    a.world.launch_bolt("totem.03", "PRfire2.kq", &proj, [65_536.0, 98_500.0, 16_500.0], [65_536.0, 98_000.0, 16_500.0], 20, "test");
    a.world.bolts_step(&FlatFloor, &[collider], &[]);
    assert_eq!(a.world.sounds.len(), 1);
    assert_eq!(a.world.sounds[0].name, crate::fight::DEFAULT_OUCH);

    // Floor-grid hit for weaponType != 4 stays silent (Q201).
    a.world.sounds.clear();
    a.world.launch_bolt("totem.04", "PRfire2.kq", &proj, [1000.0, 1000.0, 100.0], [1000.0, 0.0, -500.0], 20, "test");
    a.world.bolts_step(&FlatFloor, &[], &[]);
    assert!(a.world.sounds.is_empty(), "floor hit on Fire bolt must stay silent: {:?}", a.world.sounds);
}

#[test]
fn projectile_hit_on_object_plays_ouch_sound_and_skips_scripted_immune() {
    struct FlatFloor;
    impl crate::connor_mover::GroundLookup for FlatFloor {
        fn ground(&self, _x: f32, _y: f32) -> Option<(f32, [f32; 3])> {
            Some((0.0, [0.0, 0.0, 1.0]))
        }
    }
    let mut a = active("", &[]);
    let proj = kq8_data::characters::ProjectileKeys::from_section(
        &kq8_data::kq_text::parse(b"[Arrow]\nclassType=KQProjectile\nvelocity=9000\nmaxDistance=10000\n")[0],
    )
    .unwrap();

    let tree_pos = [2000.0, 1000.0, 0.0];
    let tree_col = crate::collide::BoxCollider {
        name: "milltree".into(),
        min: [-200.0, -200.0, 0.0],
        max: [200.0, 200.0, 1500.0],
        placement: Placement::at(tree_pos),
        kind: crate::collide::ColliderKind { collision_type: 0x1, ..Default::default() },
    };
    a.world.clickables.push(Clickable::plain("milltree", "KQObject", tree_col.min, tree_col.max, tree_col.placement, 0x1));
    a.world.object_ouch_sounds.insert("milltree".into(), "woodchop.aud".into());

    let statue_pos = [4000.0, 1000.0, 0.0];
    let statue_col = crate::collide::BoxCollider {
        name: "statue".into(),
        min: [-200.0, -200.0, 0.0],
        max: [200.0, 200.0, 1500.0],
        placement: Placement::at(statue_pos),
        kind: crate::collide::ColliderKind { collision_type: crate::fight::IMMUNE_TO_PROJECTILES | 0x1, ..Default::default() },
    };
    let mut statue_click = Clickable::plain("statue", "KQObject", statue_col.min, statue_col.max, statue_col.placement, 0x4001);
    statue_click.script = Some("statue.cs".into());
    a.world.clickables.push(statue_click);

    a.world.launch_bolt("shooter", "Prarrow.kq", &proj, [2000.0, 1400.0, 500.0], [2000.0, 800.0, 500.0], 10, "test");
    a.world.bolts_step(&FlatFloor, &[], std::slice::from_ref(&tree_col));
    assert_eq!(a.world.sounds.len(), 1);
    assert_eq!(a.world.sounds[0].name, "woodchop.aud");
    assert_eq!(a.world.sounds[0].placed.unwrap().position, tree_pos);

    a.world.sounds.clear();
    a.world.launch_bolt("shooter", "Prarrow.kq", &proj, [4000.0, 1400.0, 500.0], [4000.0, 800.0, 500.0], 10, "test");
    a.world.bolts_step(&FlatFloor, &[], &[statue_col]);
    assert!(a.world.sounds.is_empty(), "scripted 0x4000 ProjImmune object must skip ouchSound: {:?}", a.world.sounds);
    assert_eq!(a.world.immune_calls, vec!["statue".to_string()]);
}

#[test]
fn thrown_rock_plays_own_ouch_sound_on_landing_and_skips_target_ouch() {
    struct FlatFloor;
    impl crate::connor_mover::GroundLookup for FlatFloor {
        fn ground(&self, _x: f32, _y: f32) -> Option<(f32, [f32; 3])> {
            Some((0.0, [0.0, 0.0, 1.0]))
        }
    }
    let mut a = active("", &[]);
    let rock_keys = kq8_data::characters::ProjectileKeys::from_section(
        &kq8_data::kq_text::parse(b"[Rock]\nclassType=KQProjectile\nvelocity=9000\nupVelocity=9000\nmaxDistance=2500\nparabola=1\npeakHeightOffset=500\nouchSound=rock.aud\n")[0],
    )
    .unwrap();
    let tile_pos = [0.0, 1500.0, 0.0];
    let tile_col = crate::collide::BoxCollider {
        name: "tile00".into(),
        min: [-400.0, -400.0, -50.0],
        max: [400.0, 400.0, 1400.0],
        placement: Placement::at(tile_pos),
        kind: crate::collide::ColliderKind { collision_type: 0x1, ..Default::default() },
    };
    a.world.clickables.push(Clickable::plain("tile00", "KQObject", tile_col.min, tile_col.max, tile_col.placement, 0x1));
    a.world.object_ouch_sounds.insert("tile00".into(), "tileouch.aud".into());

    a.world.launch_rock("Prrock.kq", &rock_keys, [0.0, 0.0, 0.0], std::f32::consts::PI, [0.0, 1500.0, 1400.0]);
    for _ in 0..10 {
        if a.world.bolts.is_empty() {
            break;
        }
        a.world.bolts_step(&FlatFloor, &[], std::slice::from_ref(&tile_col));
    }
    assert!(a.world.bolts.is_empty());
    assert_eq!(a.world.sounds.len(), 1, "{:?}", a.world.sounds);
    assert_eq!(a.world.sounds[0].name, "rock.aud");
    assert_eq!(a.world.sounds[0].group, crate::sound::GROUP_EFFECTS);
}

#[test]
fn cls_and_con_click_item_follow_script_commands_rules_12c_and_12d() {
    let mut a = active("", &[]);
    let itl = b"[InventoryItemTypeList]\nnumItems=1\nitem0=\tKQInventoryItemType\tINVITEM_BronzePlate\t1\t0\t0\t0\t2\t0\t0\tArmor\tIDBMP_X\t1 0 0 1\tNoModeChange\t0\t1\tnone\tnone\tnone\tx.kqs\tnone\t1\t256\n";
    a.world.items = crate::item::Items::new(kq8_data::items::ItemTypes::parse(itl).0, []);
    a.world.sources.insert(
        "caller.cs".into(),
        b"cls\nset clsRet $Console::Return\nconClickItem\nset badArgsRet $Console::Return\nconClickItem missing\nset missingRet $Console::Return\nconClickItem NoName0\nset okRet $Console::Return\n"
            .to_vec(),
    );
    a.world.sources.insert(
        "armpit.cs".into(),
        b"set pickedArgs $1 $2 $3 $4\nset nestedCmdRan 1\n"
            .to_vec(),
    );
    let armor = a
        .world
        .items
        .make("INVITEM_BronzePlate", 1, Place::World { position: [50_000.0, 50_000.0, 0.0], angles: [0.0; 3] })
        .unwrap()
        .name
        .clone();
    assert_eq!(armor, "NoName0");
    a.world.known.insert(armor.to_ascii_lowercase());
    a.world.items.objects.last_mut().unwrap().script = Some("armpit.cs".into());
    a.world.connor_hands_off = true;
    a.world.connor_at = Some([0.0, 0.0, 0.0]);

    // Run through a script so we observe `$Console::Return` and synchronous nested execution.
    assert!(a.scripts.call("caller.cs", &[], &mut a.world));
    assert_eq!(a.scripts.vars.get("clsRet"), Some("0"));
    assert_eq!(a.scripts.vars.get("badArgsRet"), Some("0"));
    assert_eq!(a.scripts.vars.get("missingRet"), Some("0"));
    assert_eq!(a.scripts.vars.get("okRet"), Some("1"));
    assert_eq!(a.scripts.vars.get("pickedArgs"), Some("NoName0 ConnorAction do do"));
    assert_eq!(a.world.items.count(CONNOR, "INVITEM_BronzePlate"), 1);
    assert!(a.world.requests.is_empty(), "conClickItem must not turn Connor or queue requests: {:?}", a.world.requests);
    assert_eq!(a.test_command("cls", "t").as_deref(), Some("0"));
}

#[test]
fn use_alternate_lightmap_switches_interior_ignores_non_interior_and_returns_0() {
    let mut a = active("", &[]);
    a.add_buildings([ActiveBuilding {
        name: "gnome13".into(),
        collision_type: 0,
        script: None,
        accepts_inventory: None,
        accept_all_items: false,
        too_far_away_action: 1,
        do_not_point_at: false,
        bounds: ([0.0; 3], [0.0; 3]),
        placement: Placement::at([0.0; 3]),
    }]);
    a.world.known.insert("anvil".into());

    assert_eq!(a.test_command("useAlternateLightmap gnome13", "t").as_deref(), Some("0"));
    assert!(a.world.requests.is_empty());

    assert_eq!(a.test_command("useAlternateLightmap missing 1", "t").as_deref(), Some("0"));
    assert!(a.take_log().iter().any(|n| n.contains("useAlternateLightmap: Could not find object missing")));

    assert_eq!(a.test_command("useAlternateLightmap anvil 1", "t").as_deref(), Some("0"));
    assert!(a.world.requests.is_empty());

    assert_eq!(a.test_command("useAlternateLightmap gnome13 1", "t").as_deref(), Some("0"));
    assert_eq!(a.world.alt_lightmaps.get("gnome13"), Some(&true));
    assert!(matches!(
        a.world.requests.as_slice(),
        [Request::UseAlternateLightmap { name, alt: true, .. }] if name == "gnome13"
    ));
    a.world.requests.clear();

    assert_eq!(a.test_command("useAlternateLightmap GNOME13 0", "t").as_deref(), Some("0"));
    assert_eq!(a.world.alt_lightmaps.get("gnome13"), Some(&false));
    assert!(matches!(
        a.world.requests.as_slice(),
        [Request::UseAlternateLightmap { name, alt: false, .. }] if name == "gnome13"
    ));
}

fn boulder_anim(name: &str, pos: [f32; 3], script: Option<&str>) -> AnimObject {
    let movement = crate::door::DoorMovement {
        name: "pushston".into(),
        shape: String::new(),
        start: 0.0,
        speed: 1.0,
        repeat: true,
        cut_short: true,
        play_time: 1.0,
        frame_steps: Vec::new(),
        first_in_file: true,
        frame_parts: Vec::new(),
        cues: Vec::new(),
        transitions: Vec::new(),
    };
    let mut player = NamedAnimPlayer::new(name, vec![movement], 0, Placement::at(pos));
    player.playing = true;
    AnimObject {
        player,
        script: script.map(str::to_string),
        gone: false,
        character: None,
        translucency: None,
        boulder: Some(BoulderState { prev_pos: [0.0; 3], forced_active: false, frozen: false }),
        lava_tile: None,
        push_tile: None,
    }
}

#[test]
fn kq_boulder_startup_freezes_on_cue_50_and_delegates_other_cues() {
    let mut a = active("", &[]);
    a.world.sources.insert("b.cs".into(), b"set cueArgs $1 $2 $3\n".to_vec());
    a.add_anims([boulder_anim("boulder", [1000.0, 2000.0, 500.0], Some("b.cs"))]);
    a.world.frozen.insert("boulder".into());

    a.start();
    assert_eq!(
        a.world.anims[0].boulder,
        Some(BoulderState { prev_pos: [1000.0, 2000.0, 500.0], forced_active: true, frozen: false })
    );
    assert!(a.world.anims[0].player.phase > 0.0);
    assert!(!a.world.frozen.contains("boulder"));
    assert!(matches!(
        a.world.requests.as_slice(),
        [Request::MakeActive { name, on: true, .. }] if name == "boulder"
    ));
    a.world.requests.clear();

    for _ in 0..8 {
        a.update();
    }
    assert!(!a.world.frozen.contains("boulder"));
    assert!(a.world.anims[0].boulder.unwrap().forced_active);

    // On update 9 (now = 8/15 s > 0.5 s), Cue 50 arrives, clears forced_active, and freezes without calling b.cs.
    a.update();
    assert!(a.world.frozen.contains("boulder"));
    assert!(!a.world.anims[0].boulder.unwrap().forced_active);
    assert!(matches!(
        a.world.requests.as_slice(),
        [Request::MakeActive { name, on: false, .. }] if name == "boulder"
    ));
    assert_eq!(a.scripts.vars.get("cueArgs"), None);

    // Non-50 cues still delegate to KQObject's cue handler.
    assert_eq!(a.test_command("sendEvent 0 boulder KQCueEvent 99", "t").as_deref(), Some("0"));
    a.update();
    assert_eq!(a.scripts.vars.get("cueArgs"), Some("boulder Cue 99"));
    assert!(a.world.anims[0].boulder.unwrap().frozen);
}

#[test]
fn kq_boulder_pushed_rolls_when_connor_pushes_and_rotates_on_move_event() {
    let mut a = active("", &[]);
    a.add_anims([boulder_anim("boulder", [1000.0, 2000.0, 500.0], None)]);
    a.start();
    for _ in 0..9 {
        a.update();
    }
    assert!(a.world.frozen.contains("boulder"));
    assert!(a.world.anims[0].boulder.unwrap().frozen);
    let phase0 = a.world.anims[0].player.phase;

    // Ignored for rolling/rotation when Connor is not in Push state.
    // Also verify boulder stays frozen even if external draw-distance state clears world.frozen.
    a.world.frozen.clear();
    a.boulder_pushed("boulder", [1000.0, 2050.0, 500.0], [1000.0, 1900.0, 500.0], false);
    a.update();
    assert_eq!(a.world.anims[0].player.base.position, [1000.0, 2050.0, 500.0]);
    assert_eq!(a.world.anims[0].player.phase, phase0);

    // Ignored when position differs from prev_pos by < 1e-6.
    a.boulder_pushed("boulder", [1000.0, 2000.0, 500.0], [1000.0, 1900.0, 500.0], true);
    assert_eq!(a.world.anims[0].player.phase, phase0);

    // Pushed north (+Y) from (1000, 1900) while in Push: advances 1 update, re-freezes, queues turn +0.1 s later.
    a.boulder_pushed("boulder", [1000.0, 2050.0, 500.0], [1000.0, 1900.0, 500.0], true);
    let phase1 = a.world.anims[0].player.phase;
    assert!(phase1 > phase0);
    assert!(a.world.frozen.contains("boulder"));
    assert!(a.world.anims[0].boulder.unwrap().frozen);
    assert_eq!(a.world.anims[0].boulder.unwrap().prev_pos, [1000.0, 2050.0, 500.0]);

    // After 3 updates (now reaches +2/15 s > 0.1 s), KQMoveEvent turns boulder without advancing phase again.
    for _ in 0..3 {
        a.update();
    }
    assert_eq!(a.world.anims[0].player.phase, phase1);
    assert_eq!(a.world.anims[0].player.base.position, [1000.0, 2050.0, 500.0]);
    let yaw = crate::connor_auto::heading_towards([1000.0, 1900.0, 500.0], [1000.0, 2000.0]);
    let expected_rot = kq8_data::objects::rotation([0.0, 0.0, yaw + std::f32::consts::PI]);
    for i in 0..3 {
        for j in 0..3 {
            assert!((a.world.anims[0].player.base.rotation[i][j] - expected_rot[i][j]).abs() < 1e-4);
        }
    }

    // Scripted move updates prev_pos so next push checks from new spot.
    assert_eq!(a.test_command("move boulder 0 5000 6000 700", "t").as_deref(), Some("0"));
    assert_eq!(a.world.anims[0].boulder.unwrap().prev_pos, [5000.0, 6000.0, 700.0]);
}

#[test]
fn pushed_object_triggers_mask_1_trap() {
    use crate::trap::TrapSettings;
    let script = b"if test $2 == On\n checkDistance $1 boulder 3500\n if test $Console::Return == 1\n  set Gnome::Boulder::Hit $3\n endif\nendif\n".to_vec();
    let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], [("bouldtrp.cs".into(), script)]);
    a.add_anims([boulder_anim("boulder", [100_000.0, 91_250.0, 20_540.0], None)]);
    a.add_traps([Trap::new(TrapSettings {
        name: "Bouldtrp".into(),
        position: [100_000.0, 91_250.0, 20_700.0],
        rotation: crate::trap::IDENTITY_ROTATION,
        min: [-750.0, -750.0, 750.0],
        max: [750.0, 750.0, 750.0],
        script: Some("bouldtrp.cs".into()),
        mask: 1,
        trap_type: 0,
        inner_percent: None,
        lookup_call: false,
        spirit_damage: None,
    })]);
    a.start();

    let (min, max) = ([-850.0, -850.0, -20.0], [850.0, 850.0, 1750.0]);
    let balls = crate::collide::BallStack::from_box(min, max);
    let connor_v = Visitor { name: "Connor", collision_type: CONNOR_TYPE, from: [100_000.0, 91_250.0, 20_700.0], position: [100_000.0, 91_250.0, 20_700.0], min: [-200.0, -200.0, 0.0], max: [200.0, 200.0, 1300.0], balls: &balls };
    assert!(a.connor_moved(&connor_v).is_empty(), "mask 1 must ignore Connor");

    let boulder_v = Visitor {
        name: "boulder",
        collision_type: 257,
        from: [101_000.0, 91_250.0, 20_540.0],
        position: [100_000.0, 91_250.0, 20_540.0],
        min,
        max,
        balls: &balls,
    };
    assert_eq!(a.object_moved(&boulder_v), vec!["Bouldtrp On boulder".to_string()]);
    assert_eq!(a.scripts.vars.get("Gnome::Boulder::Hit"), Some("boulder"));
}

#[test]
fn move_boulder_emits_request_for_collider() {
    let mut a = active("", &[]);
    a.add_anims([boulder_anim("boulder", [103_894.0, 90_758.0, 20_540.0], None)]);
    a.start();
    a.world.requests.clear();

    // Rotation-only move does not emit Request::Move.
    assert_eq!(a.test_command("move boulder 1 0 0 0 0 0 1.5", "t").as_deref(), Some("0"));
    assert!(a.world.requests.is_empty(), "{:?}", a.world.requests);

    assert_eq!(a.test_command("move boulder 0 101950 91915 17470", "t").as_deref(), Some("0"));
    assert_eq!(a.world.anims[0].player.base.position, [101_950.0, 91_915.0, 17_470.0]);
    assert_eq!(a.world.anims[0].boulder.unwrap().prev_pos, [101_950.0, 91_915.0, 17_470.0]);
    assert!(matches!(
        a.world.requests.as_slice(),
        [Request::Move { who, flags: 0, position, .. }] if who == "boulder" && *position == [101_950.0, 91_915.0, 17_470.0]
    ), "{:?}", a.world.requests);
}

#[test]
fn collision_type_updates_character_for_swing_pick() {
    let mut a = active("", &[]);
    let mut c = crate::character::Character::new(false, 0x20, 0.0, false, false, true, 1);
    c.collision_type = 0x4002;
    c.bounds = Some(([-835.0, -835.0, 0.0], [835.0, 835.0, 1670.0]));
    let player = crate::named_anim::tests::still_then_open("Dragon");
    a.add_anims([AnimObject { player, script: None, gone: false, character: Some(Box::new(c)), translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
    a.start();
    a.world.anims[0].player.base.position = [100_117.0, 138_250.0, 14_915.0];

    let origin = [100_117.0, 136_000.0, 15_500.0];
    let dir = [0.0, 1.0, 0.0];
    assert!(a.world.mask_pick(origin, dir, crate::weapons::SWING_PICK, &[], &[]).is_none());

    assert_eq!(a.test_command("KQObject::collisionType Dragon -64", "t").as_deref(), Some("0"));
    assert_eq!(a.world.anims[0].character.as_ref().unwrap().collision_type, 0x4002);
    assert!(a.world.mask_pick(origin, dir, crate::weapons::SWING_PICK, &[], &[]).is_none());

    assert_eq!(a.test_command("KQObject::collisionType Dragon +64", "t").as_deref(), Some("0"));
    assert_eq!(a.world.anims[0].character.as_ref().unwrap().collision_type, 0x4042);
    let hit = a.world.mask_pick(origin, dir, crate::weapons::SWING_PICK, &[], &[]);
    assert_eq!(hit.as_ref().map(|h| (h.name.as_str(), h.collision_type, h.character)), Some(("Dragon", 0x4042, Some(0))));
}

#[test]
fn check_inventory_accepts_numeric_id_for_connor_and_world() {
    let mut a = active("", &[]);
    a.world.items = crate::item::tests::items();
    let carried = a.world.items.make("INVITEM_Crystal", 1, Place::Carried("Connor".into())).unwrap().name.clone();
    let in_world = a
        .world
        .items
        .make("INVITEM_SilverCoins", 5, Place::World { position: [100.0, 200.0, 300.0], angles: [0.0; 3] })
        .unwrap()
        .name
        .clone();
    a.world.sources.insert(
        "t.cs".into(),
        b"KQMonster::checkInventory Connor 3020 VarA\nset RetA $Console::Return\nKQMonster::checkInventory world 4030 VarB\nset RetB $Console::Return\nKQMonster::checkInventory Connor 0 VarC\nset RetC $Console::Return\n".to_vec(),
    );
    assert!(a.scripts.call("t.cs", &[], &mut a.world));
    assert_eq!(a.scripts.vars.get("RetA"), Some("1"));
    assert_eq!(a.scripts.vars.get("VarA"), Some(carried.as_str()));
    assert_eq!(a.scripts.vars.get("RetB"), Some("1"));
    assert_eq!(a.scripts.vars.get("VarB"), Some(in_world.as_str()));
    assert_eq!(a.scripts.vars.get("RetC"), Some("0"));
    assert_eq!(a.scripts.vars.get("VarC"), None);
}

#[test]
fn get_loc_and_check_distance_resolve_world_items() {
    let mut a = active("", &[]);
    a.world.items = crate::item::tests::items();
    let in_world = a
        .world
        .items
        .make("INVITEM_Crystal", 1, Place::World { position: [1000.0, 2000.0, 300.0], angles: [0.0, 0.0, 1.5] })
        .unwrap()
        .name
        .clone();
    let carried = a.world.items.make("INVITEM_SilverCoins", 5, Place::Carried("Connor".into())).unwrap().name.clone();
    let script = format!(
        "getLoc {in_world}\nset RLoc $Console::Return\ncheckDistance {in_world} 1100 2000 300 150\nset InRange $Console::Return\ncheckDistance {in_world} 1200 2000 300 150\nset OutRange $Console::Return\ngetLoc {carried}\nset RCarried $Console::Return\n"
    );
    a.world.sources.insert("t.cs".into(), script.into_bytes());
    assert!(a.scripts.call("t.cs", &[], &mut a.world));

    assert_eq!(a.scripts.vars.get("RLoc"), Some("0"));
    assert_eq!(a.scripts.vars.get("KQObject::locOnly"), Some("1000 2000 300"));
    assert!(a.scripts.vars.get("KQObject::loc").is_some_and(|l| l.starts_with("1000 2000 300 ")));
    assert_eq!(a.scripts.vars.get("InRange"), Some("1"));
    assert_eq!(a.scripts.vars.get("OutRange"), Some("0"));
    assert_eq!(a.scripts.vars.get("RCarried"), Some("1"));
}

fn shop_drop_types() -> kq8_data::items::ItemTypes {
    let row = |n: usize, name: &str, id: i64, s1: i64, s3: i64, cat: &str| {
        format!(
            "item{n}=\tKQInventoryItemType\t{name}\t{id}\t0\t{s1}\t0\t{s3}\t0\t0\t{cat}\tIDBMP_X\t1 0 0 1\tNoModeChange\t0\t1\tnone\tnone\tnone\tx.kqs\tnone\t1\t256\n"
        )
    };
    let text = format!(
        "[InventoryItemTypeList]\nnumItems=4\n{}{}{}{}",
        row(0, "INVITEM_BronzePlate", 2070, 0, 8, "Armor"),
        row(1, "INVITEM_NoArmor", 2120, 0, 0, "Armor"),
        row(2, "INVITEM_WarHammer", 1080, 50, 0, "ShortWeapon"),
        row(3, "INVITEM_Fists", 1280, 0, 0, "ShortWeapon"),
    );
    kq8_data::items::ItemTypes::parse(text.as_bytes()).0
}

#[test]
fn drop_item_moves_equipped_armor_with_rotation_unapplies_and_restores_placeholder() {
    let mut a = active("", &[]);
    a.world.items = crate::item::Items::new(shop_drop_types(), []);
    a.set_connor_stats(crate::stats::ConnorStats { stats: crate::stats::Stats([20, 10, 0, 5, 0]), level: 1 });
    let no_armor = a.world.items.add_named("NoArmor", "INVITEM_NoArmor", 1, -1, Place::Carried("Connor".into())).unwrap().name.clone();
    let bronze = a
        .world
        .items
        .make("INVITEM_BronzePlate", 1, Place::World { position: [10.0, 20.0, 30.0], angles: [-1.1, 0.0, 2.4] })
        .unwrap()
        .name
        .clone();
    a.world.known.insert(no_armor.to_ascii_lowercase());
    a.world.known.insert(bronze.to_ascii_lowercase());
    assert_eq!(a.test_command(&format!("conClickItem {bronze}"), "t").as_deref(), Some("1"));
    assert_eq!(a.world.items.get(&no_armor).map(|o| o.place.clone()), Some(Place::Gone));
    assert_eq!(a.world.connor_stats.unwrap().stats.0[3], 13);

    let script = "KQMonster::dropItem Connor INVITEM_BronzePlate 147535 43484 12595 -1.1 0 2.4\nset Ret $Console::Return\nset Dropped $NewInvItem\n";
    a.world.sources.insert("drop.cs".into(), script.as_bytes().to_vec());
    assert!(a.scripts.call("drop.cs", &[], &mut a.world));
    assert_eq!(a.scripts.vars.get("Ret"), Some("0"));
    assert_eq!(a.scripts.vars.get("Dropped"), Some(bronze.as_str()));
    let dropped_obj = a.world.items.get(&bronze).unwrap();
    assert_eq!(dropped_obj.place, Place::World { position: [147535.0, 43484.0, 12595.0], angles: [-1.1, 0.0, 2.4] });
    assert_eq!(dropped_obj.third, -1);
    assert_eq!(a.world.connor_stats.unwrap().stats.0[3], 5);
    assert_eq!(a.world.items.count("Connor", "INVITEM_BronzePlate"), 0);
    assert_eq!(a.world.items.count("Connor", "INVITEM_NoArmor"), 1);
}

#[test]
fn drop_item_keeps_script_on_short_weapon_and_restores_fists() {
    let mut a = active("", &[]);
    a.world.items = crate::item::Items::new(shop_drop_types(), []);
    a.set_connor_stats(crate::stats::ConnorStats { stats: crate::stats::Stats([20, 10, 0, 5, 0]), level: 1 });
    let fists = a.world.items.make("INVITEM_Fists", 1, Place::Carried("Connor".into())).unwrap().name.clone();
    let hammer = a
        .world
        .items
        .make("INVITEM_WarHammer", 1, Place::World { position: [60563.0, 61355.0, 18115.0], angles: [0.0; 3] })
        .unwrap()
        .name
        .clone();
    a.world.items.objects.iter_mut().find(|o| o.name == hammer).unwrap().script = Some("WarHammr.cs".into());
    a.world.known.insert(fists.to_ascii_lowercase());
    a.world.known.insert(hammer.to_ascii_lowercase());
    a.world.weapon_mode = crate::weapons::WeaponMode::Hand;
    a.world.weapon_ready = Some("INVITEM_Fists".into());
    assert_eq!(a.test_command(&format!("conClickItem {hammer}"), "t").as_deref(), Some("1"));
    assert_eq!(a.world.connor_stats.unwrap().stats.0[1], 60);
    assert_eq!(a.world.weapon_ready.as_deref(), Some("INVITEM_WarHammer"));

    let script = "KQMonster::dropItem Connor INVITEM_WarHammer 60563 61355 18115 0 0 0\nset Dropped $NewInvItem\n";
    a.world.sources.insert("dropw.cs".into(), script.as_bytes().to_vec());
    assert!(a.scripts.call("dropw.cs", &[], &mut a.world));
    assert_eq!(a.scripts.vars.get("Dropped"), Some(hammer.as_str()));
    let obj = a.world.items.get(&hammer).unwrap();
    assert_eq!(obj.script.as_deref(), Some("WarHammr.cs"));
    assert_eq!(obj.place, Place::World { position: [60563.0, 61355.0, 18115.0], angles: [0.0; 3] });
    assert_eq!(a.world.connor_stats.unwrap().stats.0[1], 10);
    assert_eq!((a.world.weapon_mode, a.world.weapon_ready.clone()), (crate::weapons::WeaponMode::None, None));
    assert_eq!(a.world.items.count("Connor", "INVITEM_Fists"), 1);
}

#[test]
fn prior_gone_kept_states_and_came_in_survive_resave() {
    let mut a = active("", &[]);
    let m = |name: &str| crate::named_anim::tests::movement(name, 0.0, 1.0, false, false, vec![]);
    let p = NamedAnimPlayer::new("obj", vec![m("open"), m("closed")], 0, Placement::at([0.0; 3]));
    let mut obj = ActiveObject {
        player: p,
        script: None,
        bounds: None,
        collision_type: 0x20,
        collision_mask: 0,
        accepts_inventory: None,
        accept_all_items: false,
        too_far_away_action: 0,
        do_not_point_at: false,
        hidden: false,
        gone: false,
        delete_when_done: false,
    };
    obj.player.phase = 1.0;
    a.add_objects([obj]);
    a.world.prior_gone.insert("goblin22".into());
    a.world.prior_kept_states.insert("obj".into());
    a.world.seed_came_in([("waterfa2.kq".into(), "Waterfall2".into())]);

    assert!(a.world.is_deleted("goblin22"));
    assert!(a.world.gone_names().contains(&"goblin22".to_string()));
    assert_eq!(a.world.kept_states().iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), vec!["obj"]);
    assert_eq!(a.world.came_in_files(), vec!["waterfa2.kq".to_string()]);

    // If a loaded object is later deleted, came_in_files omits it while gone_names keeps both.
    a.world.prior_gone.insert("waterfall2".into());
    assert!(a.world.came_in_files().is_empty());
}

#[test]
fn load_kq_copy_saves_spec_and_plain_hidden_persists_in_kept_states() {
    let mut a = active("", &[]);
    let tpl_player = crate::named_anim::tests::still_then_open("altrfire");
    a.world.set_templates([(
        "altrfire.kq".to_string(),
        Template {
            name: "altrfire".into(),
            script: None,
            placement: Placement::at([0.0; 3]),
            kind: TemplateKind::Anim { player: Box::new(tpl_player), click: None },
            dithered: 0,
            class: "KQAnimObject".into(),
        },
    )]);
    assert_eq!(a.test_command("loadKQ altrfire.kq altrfr.0 97300 95800 5950 0 0 1.57", "t").as_deref(), Some("0"));
    let came = a.world.came_in_files();
    assert_eq!(came.len(), 1);
    assert!(came[0].starts_with("altrfire.kq altrfr.0 97300 95800 5950 "), "{came:?}");
    assert_eq!(a.test_command("deleteObject altrfr.0", "t").as_deref(), Some("0"));
    assert!(a.world.came_in_files().is_empty());

    let lightng = crate::named_anim::tests::still_then_open("lightng");
    a.add_anims([AnimObject {
        player: lightng,
        script: None,
        gone: false,
        character: None,
        translucency: None,
        boulder: None,
        lava_tile: None,
        push_tile: None,
    }]);
    assert_eq!(a.test_command("KQObject::setHidden lightng 1", "t").as_deref(), Some("0"));
    let states = a.world.kept_states();
    let st = states.iter().find(|s| s.name == "lightng").expect("lightng in kept_states");
    assert_eq!(st.hidden, Some(true));
}

#[test]
fn moved_or_unhidden_characters_persist_in_kept_states() {
    let mut a = active("", &[]);
    let mk_char = |name: &str, pos: [f32; 3]| AnimObject {
        player: NamedAnimPlayer::new(
            name,
            vec![crate::named_anim::tests::movement("stop", 0.0, 1.0, true, true, vec![])],
            0,
            Placement::at(pos),
        ),
        script: None,
        gone: false,
        character: Some(Box::new(crate::character::Character::new(false, 0x20, 0.0, false, false, false, 1))),
        translucency: None,
        boulder: None,
        lava_tile: None,
        push_tile: None,
    };
    a.add_anims([
        mk_char("IdleChar", [0.0, 0.0, 0.0]),
        mk_char("Lucfight1", [100_000.0, 95_000.0, 9_400.0]),
        mk_char("LucEnd", [100_000.0, 97_000.0, 9_400.0]),
    ]);

    // Untouched characters are omitted from kept_states.
    assert!(a.world.kept_states().is_empty());

    assert_eq!(a.test_command("move Lucfight1 0 100032 101700 4660 0 0 0", "t").as_deref(), Some("0"));
    assert_eq!(a.test_command("KQObject::setHidden LucEnd 0", "t").as_deref(), Some("0"));

    let states = a.world.kept_states();
    assert!(states.iter().all(|s| s.name != "IdleChar"));
    let lf = states.iter().find(|s| s.name == "Lucfight1").expect("Lucfight1 in kept_states");
    assert_eq!(lf.placement.position, [100_032.0, 101_700.0, 4_660.0]);
    let le = states.iter().find(|s| s.name == "LucEnd").expect("LucEnd in kept_states");
    assert_eq!(le.hidden, Some(false));
}

#[test]
fn dying_character_survives_save_and_runs_die_script_after_restore() {
    use crate::fight::{Fight, HitKind};
    use kq8_data::characters::FightSettings;
    let die_script = "if test $2 == Die\n deleteObject wall\nendif\n";
    let make_world = || {
        let mut a = Active::new(
            Vars::default(),
            vec![],
            vec![],
            ["Connor".to_string(), "wall".to_string()],
            [("lucfight.cs".to_string(), die_script.as_bytes().to_vec())],
        );
        let mut ch = crate::character::Character::new(false, 0x20, 0.0, false, false, false, 1);
        ch.fight = Some(Fight::new(FightSettings {
            type_name: "lucfight".into(),
            stats: [100, 10, 0, 0, 0],
            attack_delay: 1.0,
            ranged_weapon: None,
            projectile: None,
            fire: false,
            drops: Vec::new(),
            attack_more: None,
            dead_dts: None,
            ided_kqs: None,
            projd_kqs: None,
            ouch_sound: Some("lu_ouch.aud".into()),
            normal_react_percent: None,
            special_react_anim: None,
            special_react_percent: None,
            special_connor_react_anim: None,
            surprise_line: None,
            likely_to_flee: None,
            must_flee: false,
            shoot_offsets: Vec::new(),
            from: "test".into(),
        }));
        let player = NamedAnimPlayer::new(
            "Lucfight1",
            vec![
                crate::named_anim::tests::movement("stop", 0.0, 1.0, true, true, vec![]),
                crate::named_anim::tests::movement("die", 0.0, 1.0, false, false, vec![]),
            ],
            0,
            Placement::at([100_032.0, 101_700.0, 4_660.0]),
        );
        a.world.characters_in_range.insert("lucfight1".into());
        a.add_anims([AnimObject {
            player,
            script: Some("lucfight.cs".into()),
            gone: false,
            character: Some(Box::new(ch)),
            translucency: None,
            boulder: None,
            lava_tile: None,
            push_tile: None,
        }]);
        a
    };

    let mut a = make_world();
    a.world.character_dies(0, HitKind::Normal, false);
    a.world.anims[0].player.phase = 0.5;
    assert!(!a.world.gone_names().iter().any(|n| n.eq_ignore_ascii_case("Lucfight1")));
    let states = a.world.kept_states();
    let st = states.iter().find(|s| s.name == "Lucfight1").expect("dying Lucfight1 kept");
    assert!(st.dying);
    assert!(st.movement.eq_ignore_ascii_case("die"), "got {}", st.movement);

    let mut b = make_world();
    b.world.restore_dying_character(&st.name, &st.movement, st.phase);
    assert!(!b.world.is_deleted("wall"));
    for _ in 0..25 {
        b.update();
    }
    assert!(b.world.is_deleted("wall"));
    assert!(b.world.anims[0].gone);
}

fn lava_tile_anim(name: &str) -> AnimObject {
    let mut names = vec!["stop", "up", "stopup", "down", "stop1", "up1", "stopup1", "down1"];
    let movements = names
        .drain(..)
        .enumerate()
        .map(|(idx, n)| crate::door::DoorMovement {
            name: n.to_string(),
            shape: String::new(),
            start: 0.0,
            speed: 1.0,
            repeat: false,
            cut_short: false,
            play_time: 1.0,
            frame_steps: vec![crate::door::identity(); 15],
            first_in_file: idx == 0,
            frame_parts: Vec::new(),
            cues: Vec::new(),
            transitions: Vec::new(),
        })
        .collect();
    AnimObject {
        player: NamedAnimPlayer::new(name, movements, 0, Placement::at([0.0, 0.0, 100.0])),
        script: None,
        gone: false,
        character: None,
        translucency: None,
        boulder: None,
        lava_tile: Some(crate::lava_tile::LavaTileState::default()),
        push_tile: None,
    }
}

#[test]
fn kq_lava_tile_cycle_cues_and_reversing() {
    let mut a = active("", &[]);
    a.add_anims([lava_tile_anim("tile00"), lava_tile_anim("tile43")]);

    // Test setState Connor Tile3 dispatches Request::ConnorTile3.
    assert_eq!(a.test_command("KQMonster::setState Connor Tile3", "t").as_deref(), Some("0"));
    assert!(matches!(a.world.requests.pop(), Some(Request::ConnorTile3 { .. })));

    // Cue 2403 raises tile43 (activeCount = 1, unhidden, starts "up").
    assert_eq!(a.test_command("sendEvent 0 tile43 KQCueEvent 2403", "t").as_deref(), Some("0"));
    a.update();
    assert_eq!(a.world.anims[1].player.movement_name(), "up");
    assert_eq!(a.world.anims[1].lava_tile.unwrap().active_count, 1);
    assert!(!a.world.plain_hidden.get("tile43").copied().unwrap_or(false));

    // Let "up" run to completion -> transitions to "stopup" and queues 7.0 s down.
    for _ in 0..20 {
        a.update();
    }
    assert_eq!(a.world.anims[1].player.movement_name(), "stopup");

    // Advance ~7.0 s until delayed "down" starts, then let it finish -> "stop", then 0.1 s -> "up".
    for _ in 0..115 {
        if a.world.anims[1].player.movement_name() == "down" {
            break;
        }
        a.update();
    }
    assert_eq!(a.world.anims[1].player.movement_name(), "down");
    for _ in 0..20 {
        if a.world.anims[1].player.movement_name() == "stop" {
            break;
        }
        a.update();
    }
    assert_eq!(a.world.anims[1].player.movement_name(), "stop");
    for _ in 0..5 {
        if a.world.anims[1].player.movement_name() == "up" {
            break;
        }
        a.update();
    }
    assert_eq!(a.world.anims[1].player.movement_name(), "up");
    // Advance a few updates into "up" so phase > 0 before reversing.
    a.update();
    a.update();
    a.update();

    // Mid-rise Cue 2401 sinks permanently by reversing "up" -> ends at phase 0 -> Z -50, "stop", hidden.
    let _ = a.test_command("sendEvent 0 tile43 KQCueEvent 2401", "t");
    a.update();
    assert!(a.world.anims[1].lava_tile.unwrap().reversing);
    for _ in 0..20 {
        a.update();
    }
    assert_eq!(a.world.anims[1].player.movement_name(), "stop");
    assert!((a.world.anims[1].player.base.position[2] - 50.0).abs() < 1e-3);
    assert_eq!(a.world.plain_hidden.get("tile43").copied(), Some(true));

    // Cue 2400 with bitmap locks tile00 up and swaps lvtile01.bmp.
    let _ = a.test_command("sendEvent 0 tile00 KQCueEvent 2400 lvtile03.bmp", "t");
    a.update();
    assert_eq!(a.world.anims[0].lava_tile.unwrap().mode, 1);
    assert_eq!(a.world.anims[0].player.movement_name(), "up1");
    assert_eq!(
        a.world.bmp_swaps.get("tile00"),
        Some(&vec![("lvtile01.bmp".into(), "lvtile03.bmp".into())])
    );
}

#[test]
fn batch5_lava_tile_stays_high_when_down_starts() {
    use crate::door::{identity, DoorMovement};
    let mut up_steps = vec![identity(); 31];
    for step in &mut up_steps[1..=30] {
        step.p = [0.0, 0.0, 25.0];
    }
    let mut dn_steps = vec![identity(); 51];
    for step in &mut dn_steps[26..=50] {
        step.p = [0.0, 0.0, -30.0];
    }
    let mov = |name: &str, start: f32, speed: f32, play_time: f32, steps: Vec<_>| DoorMovement {
        name: name.into(),
        shape: String::new(),
        start,
        speed,
        repeat: false,
        cut_short: speed == 0.0,
        play_time,
        frame_steps: steps,
        first_in_file: true,
        frame_parts: Vec::new(),
        cues: Vec::new(),
        transitions: Vec::new(),
    };
    let movements = vec![
        mov("stop", 0.999, 0.0, 3.3333, dn_steps.clone()),
        mov("down", 0.0, 1.0, 3.3333, dn_steps),
        mov("up", 0.0, 1.0, 2.0, up_steps.clone()),
        mov("stopup", 0.999, 0.0, 2.0, up_steps),
    ];
    let mut player = NamedAnimPlayer::new("tile00", movements, 0, Placement::at([86_640.0, 151_943.0, -700.0]));
    player.loops_move_base = true;
    let mut a = active("", &[]);
    a.add_anims([AnimObject {
        player,
        script: None,
        gone: false,
        character: None,
        translucency: None,
        boulder: None,
        lava_tile: Some(crate::lava_tile::LavaTileState::default()),
        push_tile: None,
    }]);
    assert_eq!(a.test_command("sendEvent 0 tile00 KQCueEvent 2403", "t").as_deref(), Some("0"));
    a.update();
    for _ in 0..35 {
        if a.world.anims[0].player.movement_name() == "stopup" {
            break;
        }
        a.update();
    }
    assert_eq!(a.world.anims[0].player.movement_name(), "stopup");
    assert!((a.world.anims[0].player.base.position[2] - 50.0).abs() < 1e-2);
    for _ in 0..115 {
        if a.world.anims[0].player.movement_name() == "down" {
            break;
        }
        a.update();
    }
    assert_eq!(a.world.anims[0].player.movement_name(), "down");
    // Frames 0..25 are the high vibration phase: tile must stay at full rise height (+50), not drop.
    assert!((a.world.anims[0].player.base.position[2] - 50.0).abs() < 1e-2);
    for _ in 0..15 {
        a.update();
    }
    assert!((a.world.anims[0].player.base.position[2] - 50.0).abs() < 1e-2);
    for _ in 0..50 {
        if a.world.anims[0].player.movement_name() == "stop" {
            break;
        }
        a.update();
    }
    assert_eq!(a.world.anims[0].player.movement_name(), "stop");
    assert!((a.world.anims[0].player.base.position[2] + 700.0).abs() < 1e-2);
}

#[test]
fn snowexit_connor_send_event_cue_triggers_archon_special_from_off_range() {
    let mut a = active("", &[]);
    a.world.known.insert("shpyrmid".into());
    a.world.known.insert("archon".into());
    a.world.sources.insert(
        "shpyrmid.cs".into(),
        b"if test $2 == Cue\n if test $3 == 1\n  getEndLoop Archon $1 1\n  KQMonster::setState Archon Special start\n  move Archon 0 113910 77721 17538 0 0 3.14\n else if test $3 == 300\n  if test $5 == start\n   set Snowexit::ArchonDone 1\n  endif\n endif\n endif\nendif\n".to_vec(),
    );
    let mut sh = Clickable::plain("shpyrmid", "KQObject", [-100.0; 3], [100.0; 3], Placement::at([113_815.0, 77_767.0, 16_698.0]), 33);
    sh.script = Some("shpyrmid.cs".into());
    a.world.clickables.push(sh);
    let mov = |name: &str, repeat: bool| crate::door::DoorMovement {
        name: name.into(),
        shape: String::new(),
        start: 0.0,
        speed: 1.0,
        repeat,
        cut_short: repeat,
        play_time: 1.0,
        frame_steps: Vec::new(),
        first_in_file: true,
        frame_parts: Vec::new(),
        cues: Vec::new(),
        transitions: Vec::new(),
    };
    let mut ch = crate::character::Character::new(false, 32, 0.0, false, false, false, 1);
    ch.in_range = false;
    a.add_anims([AnimObject {
        player: NamedAnimPlayer::new("Archon", vec![mov("stop", true), mov("start", false)], 0, Placement::at([100.0, 100.0, 0.0])),
        script: None,
        gone: false,
        character: Some(Box::new(ch)),
        translucency: None,
        boulder: None,
        lava_tile: None,
        push_tile: None,
    }]);
    let msg = a.world.cue_event(CONNOR, "sendEvent shpyrmid KQCueEvent 1 0");
    assert!(msg.is_some());
    a.update();
    assert_eq!(a.world.anims[0].player.movement_name(), "start");
    assert!((a.world.anims[0].player.base.position[0] - 113_910.0).abs() < 1e-3);
    a.world.characters_in_range.insert("archon".into());
    for _ in 0..25 {
        a.update();
        if a.scripts.vars.get("Snowexit::ArchonDone") == Some("1") {
            break;
        }
    }
    assert_eq!(a.scripts.vars.get("Snowexit::ArchonDone"), Some("1"));
}

#[test]
fn batch6_play_avi_set_groups_and_puzzle_command() {
    let mut doors = active("", &[]);
    doors.world.known.insert("snowmane".into());
    doors.world.known.insert("pond".into());

    // script-commands.md 12g: playAvi pushes (filename, allow_skip=false) or logs usage.
    assert_eq!(doors.test_command("playAvi", "t").as_deref(), Some("0"));
    assert!(doors.world.log.iter().any(|l| l.contains("usage:  playAvi filename")));
    assert_eq!(doors.test_command("playAvi w32mdl_1.dll", "t").as_deref(), Some("1"));
    assert_eq!(doors.world.movie_requests, vec![("w32mdl_1.dll".to_string(), false)]);

    // script-commands.md 12f: setGroupsActive3D / setGroupsActive3DFar.
    assert_eq!(doors.test_command("KQObject::setGroupsActive3D snowmane 1097", "t").as_deref(), Some("0"));
    assert_eq!(doors.test_command("KQObject::setGroupsActive3DFar snowmane 1088", "t").as_deref(), Some("0"));
    assert!(doors.world.requests.iter().any(|r| matches!(r, Request::SetGroupsActive3D { name, far: false, flags: 1097, .. } if name == "snowmane")));
    assert!(doors.world.requests.iter().any(|r| matches!(r, Request::SetGroupsActive3D { name, far: true, flags: 1088, .. } if name == "snowmane")));

    // emitters.md KQPuzzleCommand: 7th known event type -> GroundAnimPuzzle request.
    assert_eq!(doors.test_command("sendEvent 0 pond KQPuzzleCommand 2", "t").as_deref(), Some("0"));
    doors.update();
    assert!(doors.world.requests.iter().any(|r| matches!(r, Request::GroundAnimPuzzle { name, cmd: 2, .. } if name == "pond")));
}

#[test]
fn batch6_dragon_head_regrows_or_cauterizes_with_flame_sword_to_kill_dragon() {
    use crate::character::Character;
    use crate::dragon::{DragonHead, DRAGON_RESURFACE_MASK, DRAGON_RESURFACE_TYPE};
    use crate::magic_map::MapState;
    use kq8_data::characters::{AiSettings, CharacterKeys, FightSettings};

    let mv = |n: &str, rep: bool, cut: bool, cues: Vec<crate::door::Cue>| crate::named_anim::tests::movement(n, 0.0, 1.0, rep, cut, cues);
    let head_player = |name: &str, pos: [f32; 3]| {
        NamedAnimPlayer::new(
            name,
            vec![
                mv("stop", true, true, vec![]),
                mv("attack", false, false, vec![crate::door::Cue { phase: 0.5, action: "Do".into() }]),
                mv("attack2", false, false, vec![crate::door::Cue { phase: 0.5, action: "Do".into() }]),
                mv("lopt", true, false, vec![]),
                mv("synge", true, false, vec![]),
                mv("rebirth", false, false, vec![]),
            ],
            0,
            Placement::at(pos),
        )
        .with_stop_names(Some("stop"), None)
    };
    let make_head = |name: &str, pos: [f32; 3], fire: &str| {
        let k = CharacterKeys::from_section(&kq8_data::kq_text::parse(
            format!("[{name}]\nclassType=KQDragonHead\nnoTurn=1\ndeadPause=3\nbiteRad=3000\nfireFile={fire}\ncolliderMask=0\n").as_bytes(),
        )[0]).unwrap();
        let mut ai = AiSettings::from_keys(&k);
        ai.alarm_radius = 6000.0;
        ai.attack_dist = 6000.0;
        ai.team = Some("dragteam".into());
        let fs = FightSettings {
            type_name: name.into(),
            stats: [600, 200, 0, 25, 0],
            attack_delay: 1.0,
            ranged_weapon: None,
            projectile: None,
            fire: false,
            drops: vec![],
            attack_more: None,
            dead_dts: None,
            ided_kqs: None,
            projd_kqs: None,
            ouch_sound: Some("dr_ouch.aud".into()),
            normal_react_percent: None,
            special_react_anim: None,
            special_react_percent: None,
            special_connor_react_anim: None,
            surprise_line: None,
            likely_to_flee: None,
            must_flee: false,
            shoot_offsets: vec![],
            from: "test".into(),
        };
        let mut c = Character::new(false, k.flags, 0.0, false, true, false, 11);
        c.bounds = Some(([-140.0, -470.0, 0.0], [250.0, 450.0, 2170.0]));
        c.ai = Some(crate::character_ai::Ai::new(ai, pos, 1000.0, false));
        c.fight = Some(crate::fight::Fight::new(fs));
        c.dragon_head = Some(DragonHead::new(3.0, 3000.0, Some(fire.into()), 600));
        let mut p = head_player(name, pos);
        p.base.position = [pos[0] + 100.0, pos[1], pos[2]];
        AnimObject { player: p, script: None, gone: false, character: Some(Box::new(c)), translucency: None, boulder: None, lava_tile: None, push_tile: None }
    };
    let body_player = NamedAnimPlayer::new(
        "dragbody",
        vec![mv("stop", true, true, vec![]), mv("die", false, false, vec![])],
        0,
        Placement::at([182_334.0, 490_176.0, 30_902.0]),
    );
    let mut body_c = Character::new(false, 0x20, 0.0, false, true, false, 1);
    body_c.bounds = Some(([-40.0, -520.0, 0.0], [1340.0, 2210.0, 1130.0]));
    let body_fs = FightSettings {
        type_name: "dragonbody".into(),
        stats: [300, 25, 0, 100, 50_000],
        attack_delay: 1.0,
        ranged_weapon: None,
        projectile: None,
        fire: false,
        drops: vec![],
        attack_more: None,
        dead_dts: Some("db_dead.KQS".into()),
        ided_kqs: None,
        projd_kqs: None,
        ouch_sound: Some("sword.aud".into()),
        normal_react_percent: None,
        special_react_anim: None,
        special_react_percent: None,
        special_connor_react_anim: None,
        surprise_line: None,
        likely_to_flee: None,
        must_flee: false,
        shoot_offsets: vec![],
        from: "test".into(),
    };
    body_c.fight = Some(crate::fight::Fight::new(body_fs));
    body_c.dragon_body = true;

    let mut a = Active::new(
        Default::default(),
        vec![],
        vec![Clickable::plain("dragwall", "KQObject", [-10.0; 3], [10.0; 3], Placement::at([0.0; 3]), 1)],
        ["Connor".into(), "draglhed".into(), "dragrhed".into(), "dragbody".into(), "dragwall".into()],
        vec![],
    );
    let mut items = Items::default();
    items.types.types.push(kq8_data::items::ItemType {
        key: "item0".into(),
        class: "KQInventoryItemType".into(),
        name: "INVITEM_FlameSword".into(),
        id: Some(1110),
        category: "ShortWeapon".into(),
        land_sound: None,
        pickup_sound: None,
        shape: "fswd.kqs".into(),
        radius: None,
        translucency: None,
        stats: [0, 10, 0, 0, 0],
        combine: false,
        picture: String::new(),
        message: "0 0 0 0".into(),
        mode: "SwordMode".into(),
        duration: 0.0,
        use_sound: None,
        cursor: None,
        extra: None,
    });
    let _ = items.make("INVITEM_FlameSword", 1, crate::item::Place::Carried(CONNOR.into()));
    a.world.items = items;
    a.world.templates.insert("dragdbox.kq".into(), Template {
        name: "dragdbox".into(),
        class: "KQObject".into(),
        placement: Placement::at([182_974.0, 490_884.0, 30_902.0]),
        script: Some("dragwall.cs".into()),
        dithered: 0,
        kind: TemplateKind::Still { bounds: Some(([-100.0; 3], [100.0; 3])), collision_type: 33, gravity: None },
    });
    a.world.connor_stats = Some(crate::stats::ConnorStats { stats: crate::stats::Stats([10, 10, 0, 0, 100]), level: 1 });
    let map_keys = kq8_data::magic_map::MapKeys {
        name: "iceMap".into(),
        north: 100.0,
        south: 0.0,
        east: 100.0,
        west: 0.0,
        use_fog: true,
        fog_radius: None,
        hold_map_loc: false,
        is_active: false,
        blank_map: "ic_blnk.bmp".into(),
        full_map: "ic_map.bmp".into(),
        arrow_pba: String::new(),
        map_name: None,
        earned_teleport: false,
        teleport_script: None,
        teleport_portal: None,
        icons: vec![],
        runs: vec![],
    };
    a.world.map = Some(MapState::new("iceMap.kq", map_keys, None, None, None, None));
    a.world.connor_at = Some([182_500.0, 488_000.0, 32_000.0]);
    a.world.weapon_mode = crate::weapons::WeaponMode::None;
    a.add_anims([
        AnimObject { player: body_player, script: None, gone: false, character: Some(Box::new(body_c)), translucency: None, boulder: None, lava_tile: None, push_tile: None },
        make_head("draglhed", [182_734.0, 488_910.0, 32_300.0], "draglfir.kq"),
        make_head("dragrhed", [182_000.0, 488_910.0, 32_200.0], "dragrfir.kq"),
    ]);
    a.world.characters_in_range.extend(["dragbody".into(), "draglhed".into(), "dragrhed".into()]);
    struct Flat;
    impl crate::connor_mover::GroundLookup for Flat {
        fn ground(&self, _x: f32, _y: f32) -> Option<(f32, [f32; 3])> {
            Some((100.0, [0.0, 0.0, 1.0]))
        }
    }

    // Wait -> snaps head back to home.
    let _ = a.test_command("KQMonster::setState draglhed Wait", "t");
    assert_eq!(a.world.anims[1].player.base.position, [182_734.0, 488_910.0, 32_300.0]);

    // Kill draglhed WITHOUT Flame Sword melee -> plays lopt, spawns dl_cut.kqs KQAnimOnce, waits 3.0 s on Cue 300, then rebirths.
    a.world.character_dies(1, crate::fight::HitKind::Normal, false);
    assert_eq!(a.world.anims[1].player.movement_name(), "lopt");
    assert!(!a.world.anims[1].character.as_ref().unwrap().dragon_head.as_ref().unwrap().cauterized);
    // Step through dl_cut.kqs (~1 s = 15 frames) + Cue 300 + 3.0 s deadPause + 1 s rebirth.
    for _ in 0..95 {
        a.update();
        a.world.characters_ai(&Flat, &[], &[]);
    }
    let dh = a.world.anims[1].character.as_ref().unwrap().dragon_head.as_ref().unwrap();
    assert!(!dh.cut_pending && !dh.rebirthing && dh.regrow_at.is_none());
    let c = a.world.anims[1].character.as_ref().unwrap();
    assert_eq!(c.state, crate::character::State::Wait);
    assert_eq!((c.collision_type, c.collision_mask), (DRAGON_RESURFACE_TYPE, DRAGON_RESURFACE_MASK));
    assert_eq!(c.fight.as_ref().unwrap().stats.0[0], 600);
    assert!(matches!(a.world.anims[1].player.movement_name(), "stop" | "attack" | "Attack2"));
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::SpawnEmitter { file, follow, .. } if file == "draglfir.kq" && follow == "draglhed")));

    // Now draw Flame Sword in melee mode (WeaponMode::Hand) and kill both heads!
    a.world.weapon_mode = crate::weapons::WeaponMode::Hand;
    a.world.character_dies(1, crate::fight::HitKind::Fire, false);
    assert_eq!(a.world.anims[1].player.movement_name(), "synge");
    assert!(a.world.anims[1].character.as_ref().unwrap().dragon_head.as_ref().unwrap().cauterized);
    for _ in 0..25 {
        a.update();
        a.world.characters_ai(&Flat, &[], &[]);
    }
    assert_eq!(a.world.dragon_cauterized_count, 1);

    a.world.character_dies(2, crate::fight::HitKind::Fire, false);
    for _ in 0..45 {
        a.update();
        a.world.characters_ai(&Flat, &[], &[]);
    }
    assert_eq!(a.world.dragon_cauterized_count, 2);
    // Added ic_cave.bmp (48, 42), killed dragbody (+50,000 XP, db_dead.KQS corpse), loaded dragdbox, deleted heads + dragwall.
    assert!(a.world.map.as_ref().unwrap().icons.iter().any(|i| i.file == "ic_cave.bmp" && (i.x, i.y) == (48, 42)));
    assert_eq!(a.world.connor_stats.unwrap().level, 2);
    assert_eq!(a.world.connor_stats.unwrap().stats.0[4], 50_090);
    assert!(a.world.corpses.iter().any(|c| c.shape == "db_dead.KQS"));
    assert!(a.world.is_gone("draglhed") && a.world.is_gone("dragrhed") && a.world.is_gone("dragwall"));
    assert!(a.world.known.contains("dragdbox") && !a.world.is_gone("dragdbox"));
}

#[test]
fn batch7_commands_12i_to_12n_camera_health_save_kill_credits_and_die_now() {
    let mut a = active("", &[]);
    a.world.connor_stats = Some(crate::stats::ConnorStats {
        stats: crate::stats::Stats([100, 10, 0, 0, 0]),
        level: 10,
    });

    // 12i: KQObject::setFootStepSound
    assert_eq!(a.test_command("KQObject::setFootStepSound temple_e 3", "t").as_deref(), Some("0"));
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::SetFootStepSound { name, sound: 3, .. } if name == "temple_e")));

    // 12j: KQCamera::setHeight2 / setHeight + Camera unit check
    assert_eq!(a.test_command("KQCamera::setHeight2 2000", "t").as_deref(), Some("0"));
    assert_eq!(a.test_command("KQCamera::setHeight 1", "t").as_deref(), Some("0"));
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::SetCameraHeight2 { height, .. } if (*height - 2000.0).abs() < 0.01)));
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::SetCameraHeight { use_alt: true, .. })));
    let mut cam = crate::camera::Camera::new([0.0, 3000.0, crate::camera::MIN_HEIGHT]);
    cam.set_height2(2000.0);
    assert_eq!(cam.set_height(true), (1400.0, 2000.0));
    assert_eq!(cam.set_height(false), (2000.0, 1400.0));

    // 12k: KQConner::reduceHealth: level 10 (100 max): 0.5 -> 50, then 0.5 min 0.02 -> 2 (clamped from 0).
    assert_eq!(a.test_command("KQConner::reduceHealth 0.5 0.02", "t").as_deref(), Some("0"));
    assert_eq!(a.world.connor_stats.unwrap().stats.0[0], 50);
    assert_eq!(a.test_command("KQConner::reduceHealth 0.5 0.02", "t").as_deref(), Some("0"));
    assert_eq!(a.world.connor_stats.unwrap().stats.0[0], 2);

    // 12l: checkSave + Journey preservation + killGame + doCredits
    assert_eq!(a.test_command("checkSave", "t").as_deref(), Some("0"));
    a.world.saved_this_session = true;
    assert_eq!(a.test_command("checkSave", "t").as_deref(), Some("1"));
    let j = crate::journey::Journey::take(&a.world, &a.scripts.vars, "Daventry");
    assert!(j.saved_this_session);
    let mut b = active("", &[]);
    j.give(&mut b.world, &mut b.scripts.vars);
    assert!(b.world.saved_this_session);

    assert_eq!(a.test_command("killGame", "t").as_deref(), Some("0"));
    assert_eq!(a.test_command("doCredits", "t").as_deref(), Some("0"));
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::KillGame { .. })));
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::DoCredits { .. })));

    // 12m: KQMonster::setState Connor Die Now
    let words: Vec<String> = ["KQMonster::speak", "Connor", "Connor", "1000", "0", "0", "1", "1", "1"].into_iter().map(str::to_string).collect();
    a.world.speak(&words, "t");
    assert_eq!(a.test_command("KQMonster::setState Connor Die Now", "t").as_deref(), Some("0"));
    assert_eq!(a.world.connor_stats.unwrap().stats.0[0], 0);
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorDies { now: true, .. })));

    // 12n: clearstateChangeNotify lowercase alias works; beep stays unregistered (unknown).
    assert_eq!(a.test_command("KQMonster::clearstateChangeNotify wiz Connor", "t").as_deref(), Some("0"));
    assert_eq!(a.test_command("beep", "t"), None);
}

#[test]
fn batch7_kq_push_tile_chain_push_border_block_and_solve() {
    let mv = |name: &str| crate::door::DoorMovement {
        name: name.into(),
        shape: String::new(),
        start: 0.0,
        speed: 1.0,
        repeat: name == "stop",
        cut_short: false,
        play_time: 1.0,
        frame_steps: vec![crate::door::identity(); 15],
        first_in_file: name == "stop",
        frame_parts: Vec::new(),
        cues: Vec::new(),
        transitions: Vec::new(),
    };
    let make_tile = |name: &str, cell: i32, pos: [f32; 3]| AnimObject {
        player: NamedAnimPlayer::new(
            name,
            vec![mv("stop"), mv("down"), mv("up"), mv("right"), mv("left")],
            0,
            Placement::at(pos),
        ),
        script: None,
        gone: false,
        character: None,
        translucency: None,
        boulder: None,
        lava_tile: None,
        push_tile: Some(crate::push_tile::PushTile::new(cell)),
    };

    // Start almost solved: order02 is at cell 30, order01..order09 expect [11,12,13,21,22,23,31,32,33];
    // place order02 at 31 and order01 at 21, push order02 left? Even better:
    // Put order02 at 42 (row 4 border) and order01 at 11, push order02 north (0,-1 => up -> 32) solves!
    let mut a = active("door03a\n", &[]);
    a.world.known.insert("door03a".into());
    a.world.forced_first_person = false;
    a.add_anims([
        make_tile("order01", 11, [99_220.0, 131_530.0, 4_000.0]),
        make_tile("order02", 42, [100_000.0, 129_190.0, 4_000.0]),
        make_tile("order03", 13, [100_780.0, 131_530.0, 4_000.0]),
        make_tile("order04", 21, [99_220.0, 130_750.0, 4_000.0]),
        make_tile("order05", 22, [100_000.0, 130_750.0, 4_000.0]),
        make_tile("order06", 23, [100_780.0, 130_750.0, 4_000.0]),
        make_tile("order07", 31, [99_220.0, 129_970.0, 4_000.0]),
        make_tile("order08", 32, [100_000.0, 129_970.0, 4_000.0]),
        make_tile("order09", 33, [100_780.0, 129_970.0, 4_000.0]),
    ]);

    // Pushing order02 south (+10 -> cell 52, out of 5x5 grid!) is blocked -> trypush & collision restored.
    assert!(a.push_call_with_normal("order02", [0.0, 1.0, 0.0]));
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorSpecial { items, .. } if items == "AnimList=tempush.anm,AnimListOn,trypush")));
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::HandsOff { on: false, .. })));
    assert_eq!(a.world.anims[1].push_tile.unwrap().tile_pos, 42);
    a.world.requests.clear();

    // Pushing order02 north (normal (0,-1) => up, delta -10) pushes chain [order02 (42->32), order08 (32->22? Wait: order05 is at 22!)].
    // Wait: chain 42 -> 32 -> 22 -> 12 (empty!): pushes ALL THREE! Check that first, then verify blocked vs solve cleanly!
    assert!(a.push_call_with_normal("order02", [0.0, -1.0, 0.0]));
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorSpecial { items, .. } if items == "AnimList=tempush.anm,AnimListOn,tempush")));
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::Move { who, position, .. } if who == "Connor" && (*position == [100_000.0, 128_330.0, 4_025.0]))));
    // Chain moved order02(42->32), order08(32->22), order05(22->12).
    assert_eq!(a.world.anims[1].push_tile.unwrap().tile_pos, 32);
    assert_eq!(a.world.anims[7].push_tile.unwrap().tile_pos, 22);
    assert_eq!(a.world.anims[4].push_tile.unwrap().tile_pos, 12);

    // Now test exact solve case in a fresh puzzle (order01 at 10, pushed right (+1 -> 11), 12..33 already solved).
    let mut s = active("if test $2 == Cue\n set S::DoorCue $3 $4\nendif\n", &[]);
    s.world.known.insert("door03a".into());
    s.world.doors.push(crate::world::ActiveDoor {
        door: crate::door::Door::new("door03a", Vec::new(), 0, Placement::at([0.0; 3])),
        script: Some("door.cs".into()),
        bounds: Some(([-10.0; 3], [10.0; 3])),
        collision_type: 1,
        collision_mask: 1,
        accepts_inventory: None,
        accept_all_items: false,
        too_far_away_action: 0,
        do_not_point_at: false,
        gone: false,
    });
    s.world.sources.insert("door.cs".into(), b"if test $2 == Cue\n set S::DoorCue $3 $4\nendif\n".to_vec());
    s.add_anims([
        make_tile("order01", 10, [98_440.0, 131_530.0, 4_000.0]),
        make_tile("order02", 12, [100_000.0, 131_530.0, 4_000.0]),
        make_tile("order03", 13, [100_780.0, 131_530.0, 4_000.0]),
        make_tile("order04", 21, [99_220.0, 130_750.0, 4_000.0]),
        make_tile("order05", 22, [100_000.0, 130_750.0, 4_000.0]),
        make_tile("order06", 23, [100_780.0, 130_750.0, 4_000.0]),
        make_tile("order07", 31, [99_220.0, 129_970.0, 4_000.0]),
        make_tile("order08", 32, [100_000.0, 129_970.0, 4_000.0]),
        make_tile("order09", 33, [100_780.0, 129_970.0, 4_000.0]),
    ]);
    assert!(s.push_call_with_normal("order01", [-1.0, 0.0, 0.0]));
    assert_eq!(s.world.anims[0].push_tile.unwrap().tile_pos, 11);
    for _ in 0..20 {
        s.update();
    }
    assert_eq!(s.world.anims[0].player.base.position, [99_220.0, 131_530.0, 4_000.0]);
    assert_eq!(s.scripts.vars.get("S::DoorCue"), Some("1 0"));
    assert!(s.world.requests.iter().filter(|r| matches!(r, Request::CollisionType { collision_type: 1, .. })).count() == 9);
}

#[test]
fn batch7_kq_lucreto_zero_hit_taunt_move_time_and_swap() {
    use crate::character::Character;
    use kq8_data::characters::{AiSettings, CharacterKeys, FightSettings};
    let mut a = active("", &[]);
    let mut c_melee = Character::new(false, 0x20, 0.0, false, false, true, 1);
    c_melee.state = crate::character::State::Wait;
    c_melee.in_range = true;
    c_melee.lucreto = Some(crate::lucreto::Lucreto::new(2000.0, 5.0, false));
    c_melee.ai = Some(crate::character_ai::Ai::new(
        AiSettings::from_keys(&CharacterKeys::from_section(&kq8_data::kq_text::parse(
            b"[LucEnd]\nclassType=KQLucreto\nchangeDist=2000\n",
        )[0]).unwrap()),
        [100_000.0, 97_000.0, 9_400.0],
        500.0,
        false,
    ));
    c_melee.fight = Some(crate::fight::Fight::new(FightSettings {
        type_name: "lucend".into(),
        stats: [1000, 50, 0, 100, 0],
        attack_delay: 1.0,
        ranged_weapon: None,
        projectile: None,
        fire: false,
        drops: vec![],
        attack_more: None,
        dead_dts: None,
        ided_kqs: None,
        projd_kqs: None,
        ouch_sound: None,
        normal_react_percent: None,
        special_react_anim: None,
        special_react_percent: None,
        special_connor_react_anim: None,
        surprise_line: None,
        likely_to_flee: None,
        must_flee: false,
        shoot_offsets: vec![],
        from: "test".into(),
    }));

    let mut c_ranged = Character::new(false, 0x20, 0.0, false, false, false, 2);
    c_ranged.state = crate::character::State::Wait;
    c_ranged.lucreto = Some(crate::lucreto::Lucreto::new(2000.0, 5.0, true));
    let mut r_ai = AiSettings::from_keys(&CharacterKeys::from_section(&kq8_data::kq_text::parse(
        b"[LucEndFar]\nclassType=KQLucreto\ndoMode=1\nchangeDist=2000\nhidden=1\n",
    )[0]).unwrap());
    r_ai.do_mode = 1;
    c_ranged.ai = Some(crate::character_ai::Ai::new(r_ai, [100_000.0, 97_000.0, 9_400.0], 0.0, false));

    let mv_stop = || crate::door::DoorMovement {
        name: "stop".into(),
        shape: String::new(),
        start: 0.0,
        speed: 1.0,
        repeat: true,
        cut_short: true,
        play_time: 1.0,
        frame_steps: vec![crate::door::identity(); 2],
        first_in_file: true,
        frame_parts: Vec::new(),
        cues: Vec::new(),
        transitions: Vec::new(),
    };
    a.add_anims([
        AnimObject {
            player: NamedAnimPlayer::new("LucEnd", vec![mv_stop()], 0, Placement::at([100_000.0, 97_000.0, 9_400.0])),
            script: None,
            gone: false,
            character: Some(Box::new(c_melee)),
            translucency: None,
            boulder: None,
            lava_tile: None,
            push_tile: None,
        },
        AnimObject {
            player: NamedAnimPlayer::new("LucEndFar", vec![mv_stop()], 0, Placement::at([0.0, 0.0, 0.0])),
            script: None,
            gone: false,
            character: Some(Box::new(c_ranged)),
            translucency: None,
            boulder: None,
            lava_tile: None,
            push_tile: None,
        },
    ]);

    a.world.monsters.push(Monster { name: "LucEnd".into(), position: [100_000.0, 97_000.0, 9_400.0], script: None, goodbye: None, welcome_back: None });
    a.world.monsters.push(Monster { name: "LucEndFar".into(), position: [100_000.0, 97_000.0, 9_400.0], script: None, goodbye: None, welcome_back: None });
    // 0-damage hit -> 7000 0 0 51 1 taunt (e.g. ProjImmune ranged hit).
    a.world.hit_character(0, "Connor", 0, crate::fight::HitKind::Normal);
    assert!(a.world.talk.log.iter().any(|l| l.contains("LucEnd") && l.contains("7000") && l.contains("51")), "{:?}", a.world.talk.log);
    assert!(a.world.fight_log.iter().any(|l| l.contains("7000 0 0 51 1 taunt")), "{:?}", a.world.fight_log);
    assert_eq!(a.world.anims[0].character.as_ref().unwrap().ai.as_ref().unwrap().hit_count, 0);

    // Positive-damage hit (even with Protect=100) uses normal hit handling (reactback, no taunt).
    a.world.fight_log.clear();
    a.world.hit_character(0, "Connor", 50, crate::fight::HitKind::Normal);
    assert!(!a.world.fight_log.iter().any(|l| l.contains("7000 0 0 51 1 taunt")), "{:?}", a.world.fight_log);

    // Before moveTime (5.0 s): even when Connor is > 2000 units away, stays Wait without swapping.
    a.world.connor_at = Some([105_000.0, 97_000.0, 9_400.0]);
    assert!(a.world.lucreto_step(0, 1.0));
    assert!(!a.world.hidden_now("LucEnd", false));
    assert!(a.world.hidden_now("LucEndFar", true));

    // After moveTime (6.0 s): distance 5000 > changeDist 2000 -> swaps LucEnd -> LucEndFar at exact pos!
    assert!(a.world.lucreto_step(0, 6.0));
    assert!(a.world.hidden_now("LucEnd", false));
    assert!(!a.world.hidden_now("LucEndFar", true));
    assert_eq!(a.world.anims[1].player.base.position, [100_000.0, 97_000.0, 9_400.0]);
    assert!(!a.world.anims[0].character.as_ref().unwrap().gravity);
    assert!(a.world.anims[1].character.as_ref().unwrap().gravity);
}

#[test]
fn tiletps_move_and_kq_move_event_teleport_connor() {
    let mut a = active("", &[]);
    assert_eq!(a.test_command("move Connor 0. 92640 149940 600 0 0 3.14", "tiletps").as_deref(), Some("0"));
    assert_eq!(
        a.test_command("sendEvent .06 Connor KQMoveEvent 0 92640 149940 600 0 0 3.14 0", "tiletps").as_deref(),
        Some("0")
    );
    a.update();
    a.update();
    let moves: Vec<_> = a
        .world
        .requests
        .iter()
        .filter_map(|r| match r {
            Request::Move { who, flags, position, turn, .. } if who.eq_ignore_ascii_case("Connor") => {
                Some((*flags, *position, *turn))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        moves,
        vec![
            (0, [92_640.0, 149_940.0, 600.0], [0.0, 0.0, 3.14]),
            (0, [92_640.0, 149_940.0, 600.0], [0.0, 0.0, 3.14]),
        ],
        "log={:?}",
        a.world.log
    );
}

#[test]
fn lava_tile_save_restore_preserves_solved_bridge_and_mid_puzzle() {
    use crate::door::{identity, DoorMovement};
    let mv = |name: &str| DoorMovement {
        name: name.to_string(),
        shape: String::new(),
        start: 0.0,
        speed: 1.0,
        repeat: false,
        cut_short: false,
        play_time: 1.0,
        frame_steps: vec![identity(); 2],
        first_in_file: true,
        frame_parts: Vec::new(),
        cues: Vec::new(),
        transitions: Vec::new(),
    };
    let make_tile = |name: &str, x: f32, y: f32| AnimObject {
        player: NamedAnimPlayer::new(
            name,
            vec![mv("stop"), mv("down"), mv("up"), mv("stopup"), mv("stop1"), mv("down1"), mv("up1"), mv("stopup1")],
            0,
            Placement::at([x, y, -700.0]),
        ),
        script: None,
        gone: false,
        character: None,
        translucency: None,
        boulder: None,
        lava_tile: Some(crate::lava_tile::LavaTileState::default()),
        push_tile: None,
    };

    let mut a = active("", &[]);
    a.add_anims([make_tile("tile03", 92_640.0, 151_943.0), make_tile("tile12", 90_640.0, 153_943.0)]);
    // tile03 locked on center bridge at z=50 (stopup1, unhidden, lvtile01.bmp);
    // tile12 reversing mid-down1 with prime 3 bitmap.
    a.world.queue.send(a.world.now(), 0.0, "tile03", "KQCueEvent", &["2403".into()], "test");
    a.update();
    a.world.anims[0].player.base.position[2] = 50.0;
    a.world.anims[0].player.start("stopup1");
    a.world.queue.send(a.world.now(), 0.0, "tile03", "KQCueEvent", &["2400".into(), "lvtile01.bmp".into()], "test");
    a.world.queue.send(a.world.now(), 0.0, "tile12", "KQCueEvent", &["2403".into()], "test");
    a.update();
    a.world.anims[1].player.start_at_phase_with_speed("down", 0.4, 1.0);
    a.world.queue.send(a.world.now(), 0.0, "tile12", "KQCueEvent", &["2400".into(), "lvtile03.bmp".into()], "test");
    a.update();

    let saved = a.world.kept_lava_tiles();
    assert_eq!(saved.len(), 2);

    let mut b = active("", &[]);
    b.add_anims([make_tile("tile03", 92_640.0, 151_943.0), make_tile("tile12", 90_640.0, 153_943.0)]);
    b.world.restore_lava_tiles(&saved);

    assert!(!b.world.hidden_now("tile03", true));
    assert_eq!(b.world.anims[0].player.movement_name(), "stopup1");
    assert!((b.world.anims[0].player.base.position[2] - 50.0).abs() < 1e-3);
    assert_eq!(b.world.anims[0].lava_tile.unwrap().mode, 1);
    assert_eq!(b.world.bmp_swaps.get("tile03"), Some(&vec![("lvtile01.bmp".to_string(), "lvtile01.bmp".to_string())]));
    assert!(b.world.anims[1].lava_tile.unwrap().reversing);
    assert_eq!(b.world.anims[1].player.speed_override, Some(-1.0));
    assert_eq!(b.world.bmp_swaps.get("tile12"), Some(&vec![("lvtile01.bmp".to_string(), "lvtile03.bmp".to_string())]));
}

#[test]
fn lava_tile_save_restore_does_not_launch_stopped_tiles_into_sky() {
    use crate::door::{identity, DoorMovement};
    let shift_up = kq8_data::shape::Transform {
        p: [0.0, 0.0, 750.0],
        ..identity()
    };
    let mv = |name: &str, speed: f32, repeat: bool, steps: Vec<kq8_data::shape::Transform>| DoorMovement {
        name: name.to_string(),
        shape: String::new(),
        start: 0.0,
        speed,
        repeat,
        cut_short: repeat,
        play_time: 1.0,
        frame_steps: steps,
        first_in_file: true,
        frame_parts: Vec::new(),
        cues: Vec::new(),
        transitions: Vec::new(),
    };
    let make_tile = |name: &str, x: f32, y: f32| {
        let mut p = NamedAnimPlayer::new(
            name,
            vec![
                mv("stop", 0.0, true, vec![identity(), identity()]),
                mv("up", 1.0, false, vec![identity(), shift_up]),
                mv("stopup", 0.0, true, vec![identity(), shift_up]),
                mv("stop1", 0.0, true, vec![identity(), identity()]),
                mv("up1", 1.0, false, vec![identity(), shift_up]),
                mv("stopup1", 0.0, true, vec![identity(), shift_up]),
            ],
            0,
            Placement::at([x, y, -700.0]),
        );
        p.loops_move_base = true;
        AnimObject {
            player: p,
            script: None,
            gone: false,
            character: None,
            translucency: None,
            boulder: None,
            lava_tile: Some(crate::lava_tile::LavaTileState::default()),
            push_tile: None,
        }
    };

    let mut a = active("", &[]);
    a.add_anims([
        make_tile("tile01", 90_640.0, 151_943.0),
        make_tile("tile03", 92_640.0, 151_943.0),
        make_tile("tile05", 94_640.0, 151_943.0),
    ]);
    // tile01: waiting at top (stopup, mode=0, speed=0.0)
    // tile03: locked metal bridge (stopup1, mode=1, speed=0.0)
    // tile05: mid-rise (up, phase=0.4, speed=1.0)
    a.world.queue.send(a.world.now(), 0.0, "tile01", "KQCueEvent", &["2403".into()], "test");
    a.world.queue.send(a.world.now(), 0.0, "tile03", "KQCueEvent", &["2403".into()], "test");
    a.world.queue.send(a.world.now(), 0.0, "tile05", "KQCueEvent", &["2403".into()], "test");
    a.update();

    a.world.anims[0].player.base.position[2] = 50.0;
    a.world.anims[0].player.start("stopup");
    a.world.anims[1].player.base.position[2] = 50.0;
    a.world.anims[1].player.start("stopup1");
    a.world.anims[1].lava_tile.as_mut().unwrap().mode = 1;
    a.world.anims[2].player.start_at_phase_with_speed("up", 0.4, 1.0);

    let saved = a.world.kept_lava_tiles();
    assert_eq!(saved.len(), 3);
    assert_eq!(saved[0].speed, 0.0);
    assert_eq!(saved[1].speed, 0.0);
    assert_eq!(saved[2].speed, 1.0);

    let mut b = active("", &[]);
    b.add_anims([
        make_tile("tile01", 90_640.0, 151_943.0),
        make_tile("tile03", 92_640.0, 151_943.0),
        make_tile("tile05", 94_640.0, 151_943.0),
    ]);
    b.world.restore_lava_tiles(&saved);

    for _ in 0..5 {
        b.update();
    }
    // Rising tile advances through `up` normally.
    assert_eq!(b.world.anims[2].player.movement_name(), "up");
    assert!(b.world.anims[2].player.phase > 0.4);

    for _ in 0..55 {
        b.update();
    }

    // Neither stopup nor stopup1 may play or gain +750 Z per loop!
    assert!(!b.world.anims[0].player.playing);
    assert_eq!(b.world.anims[0].player.speed(), 0.0);
    assert!((b.world.anims[0].player.base.position[2] - 50.0).abs() < 1e-3);

    assert!(!b.world.anims[1].player.playing);
    assert_eq!(b.world.anims[1].player.speed(), 0.0);
    assert!((b.world.anims[1].player.base.position[2] - 50.0).abs() < 1e-3);
}

#[test]
fn dragon_head_save_restore_preserves_cauterized_and_severed_regrowth() {
    use crate::character::Character;
    use crate::door::{identity, DoorMovement};
    use crate::dragon::DragonHead;
    use kq8_data::characters::{AiSettings, CharacterKeys, FightSettings};

    let mv = |name: &str, rep: bool| DoorMovement {
        name: name.to_string(),
        shape: String::new(),
        start: 0.0,
        speed: 1.0,
        repeat: rep,
        cut_short: rep,
        play_time: 1.0,
        frame_steps: vec![identity(); 3],
        first_in_file: true,
        frame_parts: Vec::new(),
        cues: Vec::new(),
        transitions: Vec::new(),
    };
    let make_head = |name: &str, fire: &str| {
        let k = CharacterKeys::from_section(
            &kq8_data::kq_text::parse(b"[h]\nclassType=KQDragonHead\nalarmDist=6000\nattackDist=6000\nnoTurn=1\n")[0],
        )
        .unwrap();
        let mut c = Character::new(false, k.flags, 0.0, false, true, false, 1);
        c.fight = Some(crate::fight::Fight::new(FightSettings {
            type_name: name.into(),
            stats: [600, 200, 0, 25, 0],
            attack_delay: 1.0,
            ranged_weapon: None,
            projectile: None,
            fire: false,
            drops: vec![],
            attack_more: None,
            dead_dts: None,
            ided_kqs: None,
            projd_kqs: None,
            ouch_sound: None,
            normal_react_percent: None,
            special_react_anim: None,
            special_react_percent: None,
            special_connor_react_anim: None,
            surprise_line: None,
            likely_to_flee: None,
            must_flee: false,
            shoot_offsets: vec![],
            from: "test".into(),
        }));
        c.dragon_head = Some(DragonHead::new(3.0, 3000.0, Some(fire.into()), 600));
        c.ai = Some(crate::character_ai::Ai::new(AiSettings::from_keys(&k), [182_000.0, 488_910.0, 32_200.0], 0.0, false));
        AnimObject {
            player: NamedAnimPlayer::new(
                name,
                vec![mv("Wait", true), mv("lopt", false), mv("synge", false), mv("rebirth", false)],
                0,
                Placement::at([182_000.0, 488_910.0, 32_200.0]),
            ),
            script: None,
            gone: false,
            character: Some(Box::new(c)),
            translucency: None,
            boulder: None,
            lava_tile: None,
            push_tile: None,
        }
    };

    let mut a = active("", &[]);
    a.add_anims([make_head("draglhed", "draglfir.kq"), make_head("dragrhed", "dragrfir.kq")]);
    // Left head killed with Flame Sword (cauterized), right head severed with ordinary sword.
    a.world.weapon_mode = crate::weapons::WeaponMode::Hand;
    a.world.items.objects.push(crate::item::ItemObject {
        name: "fswd".into(),
        kind: crate::fight::FLAME_SWORD.into(),
        quantity: 1,
        third: 0,
        place: crate::item::Place::Carried(CONNOR.into()),
        hidden: false,
        script: None,
        do_not_point_at: false,
        added: 1,
    });
    a.world.dragon_head_dies(0, crate::fight::HitKind::Normal, 1.0);
    a.world.anims[0].character.as_deref_mut().unwrap().dragon_head.as_mut().unwrap().cut_pending = false;

    a.world.weapon_mode = crate::weapons::WeaponMode::None;
    a.world.dragon_head_dies(1, crate::fight::HitKind::Normal, 1.0);
    // Simulate save during cut_pending (before Cue 300) AND check gone_names omits both heads.
    let gone = a.world.gone_names();
    assert!(!gone.contains(&"draglhed".to_string()) && !gone.contains(&"dragrhed".to_string()), "{gone:?}");
    let saved = a.world.kept_dragon_heads();
    assert_eq!(saved.len(), 2);

    let mut b = active("", &[]);
    b.add_anims([make_head("draglhed", "draglfir.kq"), make_head("dragrhed", "dragrfir.kq")]);
    b.world.set_current_time(1.6);
    b.world.restore_dragon_heads(&saved, true, false);
    assert_eq!(b.world.dragon_cauterized_count, 1);
    assert!(b.world.dragon_cauterize_spoken);
    // Right head had cut_pending without regrow_at -> restore schedules regrowth at now + deadPause (4.6).
    let regrow = b.world.anims[1].character.as_deref().unwrap().dragon_head.as_ref().unwrap().regrow_at.unwrap();
    assert!((regrow - (b.world.now() + 3.0)).abs() < 1e-6, "regrow={regrow}");
    assert_eq!(b.world.anims[0].player.movement_name(), "synge");
    assert_eq!(b.world.anims[1].player.movement_name(), "lopt");
    // Advance past 4.6s: right head regrows!
    b.world.dragon_regrow_step(4.7);
    assert!(b.world.anims[1].character.as_deref().unwrap().dragon_head.as_ref().unwrap().rebirthing);
}

#[test]
fn load_kq_dormant_reloads_after_delete_object() {
    let mut a = active("", &[]);
    a.world.sources.insert("place.cs".into(), b"loadKQ pyramid.kq\n".to_vec());
    a.world.sources.insert("take.cs".into(), b"deleteObject pyramid\n".to_vec());
    a.set_dormant([("PYRAMID.KQ".to_string(), "pyramid".to_string(), None)]);

    // First placement: loads pyramid from dormant.
    a.scripts.call("place.cs", &[], &mut a.world);
    let first_loads: Vec<_> = a
        .world
        .requests
        .iter()
        .filter(|r| matches!(r, Request::Load { name, .. } if name == "pyramid"))
        .collect();
    assert_eq!(first_loads.len(), 1);
    assert!(!a.world.is_deleted("pyramid"));
    assert_eq!(a.world.came_in_files(), vec!["pyramid.kq".to_string()]);
    a.world.requests.clear();
    a.update();

    // Player picks crystal pyramid back up: deleteObject hides pyramid.
    a.scripts.call("take.cs", &[], &mut a.world);
    assert!(a.world.is_deleted("pyramid"));
    a.world.requests.clear();
    a.update();

    // Second placement in a later event: pyramid reloads cleanly from dormant!
    a.scripts.call("place.cs", &[], &mut a.world);
    let second_loads: Vec<_> = a
        .world
        .requests
        .iter()
        .filter(|r| matches!(r, Request::Load { name, .. } if name == "pyramid"))
        .collect();
    assert_eq!(second_loads.len(), 1);
    assert!(!a.world.is_deleted("pyramid"));
    assert_eq!(a.world.came_in_files(), vec!["pyramid.kq".to_string()]);
}

#[test]
fn connor_in_trap_and_remove_from_trap_q213() {
    use crate::collide::BallStack;
    use crate::trap::{TrapSettings, STICKY};
    let words = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
    let make_trap = |name: &str, trap_type: u32, inner: Option<f32>| {
        Trap::new(TrapSettings {
            name: name.into(),
            position: [0.0; 3],
            rotation: crate::trap::IDENTITY_ROTATION,
            min: [-500.0, -500.0, 0.0],
            max: [500.0, 500.0, 1000.0],
            script: Some("portal.cs".into()),
            mask: 4,
            trap_type,
            inner_percent: inner,
            lookup_call: false,
            spirit_damage: None,
        })
    };
    let mut a = active("", &[]);
    a.world.sources.insert("portal.cs".into(), b"set P::Called $2 $3\n".to_vec());
    a.add_traps([
        make_trap("portalt6", STICKY, Some(0.9)),
        make_trap("gone_trap", 0, None),
    ]);
    a.world.traps[1].gone = true;
    a.world.traps[0].set_pending(vec!["Connor".into()]);

    // KQConner::inTrap: wrong arg count, missing trap, wrong case, gone trap, pending-only -> "0".
    assert_eq!(a.world.world_command(&words("KQConner::inTrap"), "t"), Some("0".into()));
    assert_eq!(a.world.world_command(&words("KQConner::inTrap a b"), "t"), Some("0".into()));
    assert_eq!(a.world.world_command(&words("KQConner::inTrap missing"), "t"), Some("0".into()));
    assert_eq!(a.world.world_command(&words("KQConner::inTrap PORTALT6"), "t"), Some("0".into()));
    assert_eq!(a.world.world_command(&words("KQConner::inTrap gone_trap"), "t"), Some("0".into()));
    assert_eq!(a.world.world_command(&words("KQConner::inTrap portalt6"), "t"), Some("0".into()));

    // KQConner::removeFromTrap: wrong arg count, missing trap, wrong case, gone trap -> "0", pending untouched.
    assert_eq!(a.world.world_command(&words("KQConner::removeFromTrap"), "t"), Some("0".into()));
    assert_eq!(a.world.world_command(&words("KQConner::removeFromTrap a b"), "t"), Some("0".into()));
    assert_eq!(a.world.world_command(&words("KQConner::removeFromTrap missing"), "t"), Some("0".into()));
    assert_eq!(a.world.world_command(&words("KQConner::removeFromTrap PORTALT6"), "t"), Some("0".into()));
    assert_eq!(a.world.world_command(&words("KQConner::removeFromTrap gone_trap"), "t"), Some("0".into()));
    assert_eq!(a.world.traps[0].pending_trapped, vec!["Connor".to_string()]);

    // While Connor is in pending_trapped and another visitor is live inside:
    // removeFromTrap removes Connor ONLY from pending_trapped without touching inside/shrunk or calling Off/Cue 302.
    a.world.traps[0].inside.push("Other".into());
    a.world.traps[0].shrunk = false;
    assert_eq!(a.world.world_command(&words("KQConner::removeFromTrap portalt6"), "t"), Some("0".into()));
    assert!(a.world.traps[0].pending_trapped.is_empty());
    assert_eq!(a.world.traps[0].inside, vec!["Other".to_string()]);
    assert!(!a.world.traps[0].shrunk);
    assert!(a.scripts.vars.get("P::Called").is_none());
    assert!(a.world.calls_out.is_empty());

    // Clearing pending_trapped unblocks normal On entry for Connor (here alone after removing Other).
    a.world.traps[0].inside.clear();
    a.world.traps[0].shrunk = true;
    let balls = BallStack::from_box([-200.0, -200.0, 0.0], [200.0, 200.0, 1300.0]);
    let v = Visitor {
        name: CONNOR,
        collision_type: CONNOR_TYPE,
        from: [0.0; 3],
        position: [0.0; 3],
        min: [-200.0, -200.0, 0.0],
        max: [200.0, 200.0, 1300.0],
        balls: &balls,
    };
    let calls = a.connor_moved(&v);
    assert_eq!(calls, vec!["portalt6 On Connor".to_string()]);
    assert_eq!(a.world.world_command(&words("KQConner::inTrap portalt6"), "t"), Some("1".into()));

    // kept_trap_visitors & apply_pending_trap_visitors round-trip (case-insensitive trap match).
    let kept = a.world.kept_trap_visitors();
    assert_eq!(kept, vec![("portalt6".to_string(), vec![CONNOR.to_string()])]);
    let mut b = active("", &[]);
    b.add_traps([make_trap("portalt6", 0, None), make_trap("gone_trap", 0, None)]);
    b.world.traps[1].gone = true;
    b.world.apply_pending_trap_visitors(&[
        ("PORTALT6".to_string(), vec![CONNOR.to_string()]),
        ("gone_trap".to_string(), vec![CONNOR.to_string()]),
    ]);
    assert_eq!(b.world.traps[0].pending_trapped, vec![CONNOR.to_string()]);
    assert!(b.world.traps[1].pending_trapped.is_empty());

    // Q208: SageGnomeEarnedTeleport syncs with map_marks.sage_gnome.
    assert_eq!(a.world.world_command(&words("setConnorFlag SageGnomeEarnedTeleport 1"), "t"), Some("0".into()));
    assert!(a.world.map_marks.sage_gnome);
    assert_eq!(a.world.world_command(&words("getConnorFlag SageGnomeEarnedTeleport"), "t"), Some("1".into()));
    assert_eq!(a.world.world_command(&words("setConnorFlag SageGnomeEarnedTeleport 0"), "t"), Some("0".into()));
    assert!(!a.world.map_marks.sage_gnome);
    assert_eq!(a.world.world_command(&words("getConnorFlag SageGnomeEarnedTeleport"), "t"), Some("0".into()));
    a.world.map_marks.sage_gnome = true;
    assert_eq!(a.world.world_command(&words("getConnorFlag SageGnomeEarnedTeleport"), "t"), Some("1".into()));
}

#[test]
fn firetrap_template_and_standing_still_liquid_damage() {
    use crate::collide::BallStack;
    let words = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
    let firetrap_cs = "if test $2 == On\n  KQObject::lightOnFire $3 1\nelse if test $2 == Off\n  KQObject::lightOnFire $3 0\nendif\nendif\n";
    let mut a = active("", &[]);
    a.world.sources.insert("firetrap.cs".into(), firetrap_cs.as_bytes().to_vec());
    a.world.connor_stats = Some(crate::stats::ConnorStats { stats: Stats([40, 10, 5, 0, 0]), level: 4 });
    a.scripts.vars.set("KQWorld::PoisonTime", "5".into());
    let ts = crate::trap::TrapSettings {
        name: "firetrap".into(),
        position: [0.0; 3],
        rotation: crate::trap::IDENTITY_ROTATION,
        min: [-2080.0, -340.0, 0.0],
        max: [2020.0, 250.0, 4410.0],
        script: Some("firetrap.cs".into()),
        mask: 4,
        trap_type: 0,
        inner_percent: None,
        lookup_call: false,
        spirit_damage: None,
    };
    a.world.set_templates(vec![(
        "firetrap.kq".into(),
        Template {
            name: "firetrap".into(),
            script: Some("firetrap.cs".into()),
            placement: Placement::at([0.0; 3]),
            kind: TemplateKind::Trap(Box::new(ts)),
            dithered: 0,
            class: "KQTrap".into(),
        },
    )]);

    // 1. loadKQ spawns live rotated KQTrap (keeping local min/max + 3x3 rotation) and records it in came_in.
    assert_eq!(a.world.world_command(&words("loadKQ firetrap.kq firetrap.0 97300 95800 5950 0 0 1.57"), "t"), Some("0".into()));
    assert_eq!(a.world.traps.len(), 1);
    assert_eq!(a.world.traps[0].settings.name, "firetrap.0");
    assert_eq!(a.world.traps[0].settings.min, [-2080.0, -340.0, 0.0]);
    assert_eq!(a.world.traps[0].settings.max, [2020.0, 250.0, 4410.0]);
    assert!((a.world.traps[0].current_box().1[0] - (97300.0 + 342.0)).abs() < 3.0);
    assert_eq!(a.world.came_in.len(), 1);
    assert!(a.world.came_in[0].0.starts_with("firetrap.kq firetrap.0 97300 95800 5950"));

    // 2. Intended across-pass sweep enters firetrap.0 even when altrfr.0's 25-unit pull-back stops Connor at X=97865.
    let balls = BallStack::from_box([-200.0, -200.0, 0.0], [200.0, 200.0, 1300.0]);
    a.connor_step_traps(
        [97973.0, 95800.0, 5950.0],
        [97865.0, 95800.0, 5950.0],
        Some(([97973.0, 95800.0, 5950.0], [97765.0, 95800.0, 5950.0])),
        true,
        CONNOR,
        [-200.0, -200.0, 0.0],
        [200.0, 200.0, 1300.0],
        &balls,
    );
    assert!(a.world.on_fire.contains("connor"));

    // 3. Standing still / pushing against altrfr.0 (committed_move = false) keeps Connor burning and deals Fire damage.
    a.connor_step_traps(
        [97865.0, 95800.0, 5950.0],
        [97865.0, 95800.0, 5950.0],
        Some(([97865.0, 95800.0, 5950.0], [97657.0, 95800.0, 5950.0])),
        false,
        CONNOR,
        [-200.0, -200.0, 0.0],
        [200.0, 200.0, 1300.0],
        &balls,
    );
    assert!(a.world.on_fire.contains("connor"));
    let before = a.world.connor_stats.unwrap().stats.0[0];
    let dry_still = crate::water::LiquidSample { flags: 0, surface: 5950.0, feet: 5950.0, moved: false };
    a.connor_liquid(dry_still);
    let after = a.world.connor_stats.unwrap().stats.0[0];
    assert!(after < before, "on_fire must hurt while standing still: {before} -> {after}");
    assert!(a.world.log.iter().any(|l| l.contains("kind Fire")), "expected Fire hit log");
    assert!(a.world.log.iter().any(|l| l.contains("KQSound::play poison")), "expected poison sound log");

    // 4. Backing away or turning (committed_move = true outside the rotated box) clears on_fire and dry floor stops hurting.
    a.connor_step_traps(
        [97865.0, 95800.0, 5950.0],
        [97920.0, 95800.0, 5950.0],
        Some(([97865.0, 95800.0, 5950.0], [97920.0, 95800.0, 5950.0])),
        true,
        CONNOR,
        [-200.0, -200.0, 0.0],
        [200.0, 200.0, 1300.0],
        &balls,
    );
    assert!(!a.world.on_fire.contains("connor"));
    let hp_after_leave = a.world.connor_stats.unwrap().stats.0[0];
    a.connor_liquid(dry_still);
    assert_eq!(a.world.connor_stats.unwrap().stats.0[0], hp_after_leave);

    // 5. Standing still in deep POISON water (not on fire) also deals damage.
    let poison_still = crate::water::LiquidSample { flags: kq8_data::envinfo::POISON, surface: 6500.0, feet: 5950.0, moved: false };
    a.connor_liquid(poison_still);
    assert!(a.world.connor_stats.unwrap().stats.0[0] < hp_after_leave, "standing still in deep poison must hurt");
}

struct SpiritFlatGround;
impl crate::connor_mover::GroundLookup for SpiritFlatGround {
    fn ground(&self, _x: f32, _y: f32) -> Option<(f32, [f32; 3])> {
        Some((500.0, [0.0, 0.0, 1.0]))
    }
}

fn test_spirit(name: &str, home: [f32; 3], pos: [f32; 3]) -> AnimObject {
    use crate::character::Character;
    use crate::fight::Fight;
    use crate::named_anim::tests::movement;
    use crate::named_anim::NamedAnimPlayer;
    let ms = vec![
        movement("attack", 0.0, 2.667, false, false, vec![]),
        movement("birth", 0.0, 1.333, false, false, vec![]),
        movement("stop", 0.0, 2.667, true, true, vec![]),
        movement("walk", 0.0, 2.667, true, true, vec![]),
    ];
    let base = crate::collide::Placement { rotation: crate::door::identity().m, position: pos };
    let mut player = NamedAnimPlayer::new(name, ms, 2, base);
    player.movements[3].frame_steps = vec![kq8_data::shape::Transform { m: crate::door::identity().m, p: [0.0, 120.0, 0.0], flags: 0 }];
    // monUseGravity=0, has_birth=true, shapeless (bounds = None).
    let mut c = Character::new(false, 0x10, 0.0, true, false, false, 7);
    c.unborn = true;
    c.collision_mask = 0;
    let kq = kq8_data::kq_text::parse(b"[Spirit]\nclassType=KQMonster\nanimFile=spirit.anm\n");
    let mut s = kq8_data::characters::AiSettings::from_keys(&kq8_data::characters::CharacterKeys::from_section(&kq[0]).unwrap());
    s.alarm_radius = 30_000.0;
    s.home_radius = 3_000.0;
    s.chase_radius = 6_000.0;
    s.attack_dist = 750.0;
    s.wanders = true;
    s.wander = kq8_data::characters::Wander::Patrol(vec![[0.0, 0.0, -1.0], [100_000.0, 0.0, -1.0]]);
    c.ai = Some(crate::character_ai::Ai::new(s, home, 1000.0, false));
    c.fight = Some(Fight::new(crate::fight::tests::settings([1000, 20, 20, 100, 0], 1.0)));
    AnimObject { player, script: None, gone: false, character: Some(Box::new(c)), translucency: Some(125.0), boulder: None, lava_tile: None, push_tile: None }
}

#[test]
fn wandering_spirit_go_home_wakes_unborn_flies_and_zaps_connor() {
    let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], []);
    a.world.connor_stats = Some(crate::stats::ConnorStats {
        stats: Stats([100, 10, 0, 0, 0]),
        level: 10,
    });
    a.world.connor_at = Some([1000.0, 1000.0, 500.0]);
    a.add_anims([test_spirit("spirit1", [10_000.0, 1000.0, 500.0], [1000.0, 1000.0, 500.0])]);
    a.world.characters_in_range.insert("spirit1".into());
    a.world.max_monsters = 6;

    // First update puts it in Birth (hidden).
    a.update();
    a.world.characters_ai(&SpiritFlatGround, &[], &[]);
    assert_eq!(a.world.anims[0].character.as_ref().unwrap().state, crate::character::State::Birth);
    assert!(a.world.anims[0].character.as_ref().unwrap().unborn);

    // KQMonster::goHome wakes a shapeless Unborn spirit without joining active_list.
    assert_eq!(a.world.world_command(&["KQMonster::goHome".into(), "spirit1".into()], "t").as_deref(), Some("0"));
    assert!(a.world.active_list.is_empty(), "goHome must not join active_list");

    // Next update rises into Wait (birth, unhidden, gravity still off), then enters Move (walk waiting for birth).
    a.update();
    a.world.characters_ai(&SpiritFlatGround, &[], &[]);
    {
        let c = a.world.anims[0].character.as_ref().unwrap();
        assert!(!c.unborn);
        assert!(!c.gravity, "monUseGravity=0 must stay off after rising");
        assert_eq!(c.state, crate::character::State::Move);
        assert_eq!(a.world.anims[0].player.movement_name(), "birth");
        assert!(!c.ai.as_ref().unwrap().active);
    }

    // Run until sight check passes and within 750 units: first zap fires immediately.
    let hp_before = a.world.connor_stats.unwrap().stats.0[0];
    while a.world.updates < 16 {
        a.update();
        a.world.characters_ai(&SpiritFlatGround, &[], &[]);
    }
    let hp_after_zap = a.world.connor_stats.unwrap().stats.0[0];
    assert!(hp_after_zap < hp_before, "expected spirit zap: {hp_before} -> {hp_after_zap}");
    assert!(a.world.fight_log.iter().any(|l| l.contains("spirit zap on Connor") && l.contains("Normal damage 20")));
    assert!(a.world.fight_log.iter().any(|l| l.contains("hit by Terrain (spirit1)")));

    // Within 1.0 s cooldown: no second zap yet.
    let zap_count_before = a.world.fight_log.iter().filter(|l| l.contains("spirit zap on Connor")).count();
    a.update();
    a.world.characters_ai(&SpiritFlatGround, &[], &[]);
    assert_eq!(a.world.fight_log.iter().filter(|l| l.contains("spirit zap on Connor")).count(), zap_count_before);

    // After 1.0 s cooldown (15 more updates), still in sight and < 750: zaps again.
    while a.world.updates < 33 {
        a.update();
        a.world.characters_ai(&SpiritFlatGround, &[], &[]);
    }
    assert!(a.world.fight_log.iter().filter(|l| l.contains("spirit zap on Connor")).count() >= zap_count_before + 1);

    // Move Connor far away (>= 750): no new zap.
    a.world.connor_at = Some([5000.0, 1000.0, 500.0]);
    let zap_count_far = a.world.fight_log.iter().filter(|l| l.contains("spirit zap on Connor")).count();
    while a.world.updates < 55 {
        a.update();
        a.world.characters_ai(&SpiritFlatGround, &[], &[]);
    }
    assert_eq!(a.world.fight_log.iter().filter(|l| l.contains("spirit zap on Connor")).count(), zap_count_far);
}

#[test]
fn wandering_spirit_sptrap_wakes_active_no_zap_and_off_range_returns_unborn() {
    let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], []);
    a.world.connor_stats = Some(crate::stats::ConnorStats {
        stats: Stats([100, 10, 0, 0, 0]),
        level: 10,
    });
    a.world.connor_at = Some([1000.0, 1000.0, 500.0]);
    a.add_anims([test_spirit("spirit4", [50_000.0, 50_000.0, 500.0], [1000.0, 1000.0, 500.0])]);
    a.world.characters_in_range.insert("spirit4".into());
    a.world.max_monsters = 6;

    // First update -> Birth; sight check on update 15 wakes it onto active_list without alarming or zapping.
    while a.world.updates < 20 {
        a.update();
        a.world.characters_ai(&SpiritFlatGround, &[], &[]);
    }
    {
        let c = a.world.anims[0].character.as_ref().unwrap();
        assert!(!c.unborn);
        assert!(c.ai.as_ref().unwrap().active);
        assert!(!c.ai.as_ref().unwrap().alarmed);
        assert_eq!(c.state, crate::character::State::Wait);
    }
    assert_eq!(a.world.connor_stats.unwrap().stats.0[0], 100, "active spirit without goHome must not zap");

    // Going off-range while active and going home returns it to Unborn at home (leaving go_home unchanged).
    a.world.anims[0].character.as_deref_mut().unwrap().ai.as_mut().unwrap().go_home = true;
    a.world.anims[0].character.as_deref_mut().unwrap().ai.as_mut().unwrap().on_way_home = true;
    a.world.characters_in_range.clear();
    a.world.characters_ai(&SpiritFlatGround, &[], &[]);
    let c = a.world.anims[0].character.as_ref().unwrap();
    assert_eq!(c.state, crate::character::State::Birth);
    assert!(c.unborn);
    assert_eq!(a.world.anims[0].player.base.position, [50_000.0, 50_000.0, 500.0]);
    assert!(c.ai.as_ref().unwrap().go_home, "mustGoHome stays set after off-range return to Unborn");
    assert!(!c.ai.as_ref().unwrap().on_way_home);
}

#[test]
fn animated_template_feather_moves_click_box_and_becomes_clickable_after_endloop() {
    let feather_cs = "\
if test $2 == ConnorAction
    deleteObject $1
    give INVITEM_Crystal 1
else if test $2 == EndLoop
    if test $3 == fall
        KQObject::collisionType $1 32
    endif
endif
endif
";
    let mut a = Active::new(
        Vars::default(),
        vec![],
        vec![],
        ["Connor".to_string()],
        [("feather.cs".into(), feather_cs.as_bytes().to_vec())],
    );
    a.world.items = crate::item::Items::new(crate::item::tests::types(), []);
    let stop = crate::door::DoorMovement {
        name: "stop".into(),
        shape: String::new(),
        start: 0.0,
        speed: 0.0,
        repeat: false,
        cut_short: true,
        play_time: 1.0,
        frame_steps: vec![crate::door::identity(); 2],
        first_in_file: true,
        frame_parts: Vec::new(),
        cues: Vec::new(),
        transitions: Vec::new(),
    };
    let fall = crate::door::DoorMovement {
        name: "fall".into(),
        shape: String::new(),
        start: 0.0,
        speed: 1.0,
        repeat: false,
        cut_short: true,
        play_time: 0.2,
        frame_steps: vec![crate::door::identity(); 4],
        first_in_file: true,
        frame_parts: Vec::new(),
        cues: Vec::new(),
        transitions: Vec::new(),
    };
    let player = NamedAnimPlayer::new("feather", vec![stop, fall], 0, Placement::at([0.0; 3]));
    a.world.set_templates([(
        "feather.kq".to_string(),
        Template {
            name: "feather".into(),
            script: Some("feather.cs".into()),
            placement: Placement::at([0.0; 3]),
            kind: TemplateKind::Anim {
                player: Box::new(player),
                click: Some(TemplateClick {
                    bounds: ([-280.0, 430.0, 0.0], [270.0, 610.0, 50.0]),
                    collision_type: 1,
                    accepts_inventory: None,
                    accept_all_items: false,
                    too_far_away_action: 0,
                    do_not_point_at: false,
                }),
            },
            dithered: 0,
            class: "KQAnimObject".into(),
        },
    )]);

    assert_eq!(a.test_command("loadKQ feather.kq feather 217250 204900 1000 0 0 0", "t").as_deref(), Some("0"));
    assert_eq!(a.test_command("move feather 3 0 -100 0 0 0 3.14", "t").as_deref(), Some("0"));

    // Clickable box was spawned and moved/rotated with the animated object, and starts non-clickable (type 1).
    let c = a.world.clickables.iter().find(|c| c.name == "feather").expect("feather clickable registered");
    assert_eq!(c.collision_type, 1);
    assert!((c.placement.position[1] - 204_800.0).abs() < 1.0, "moved y: {:?}", c.placement.position);
    assert!(c.placement.rotation[1][1] < -0.99, "rotated by pi: {:?}", c.placement.rotation);

    // Trigger fall animation and advance until EndLoop runs `KQObject::collisionType feather 32`.
    assert_eq!(a.test_command("sendEvent 0 feather KQAnimPlayEvent fall", "t").as_deref(), Some("0"));
    for _ in 0..8 {
        a.update();
    }
    let c = a.world.clickables.iter().find(|c| c.name == "feather").unwrap();
    assert_eq!(c.collision_type & crate::click::CLICKABLE, crate::click::CLICKABLE, "feather must be clickable after fall EndLoop");

    // Clicking feather runs feather.cs -> deletes feather and gives INVITEM_Feather.
    a.click("feather", [217_250.0, 204_200.0, 1000.0], 2350.0, None);
    assert!(a.world.clickables.iter().find(|c| c.name == "feather").unwrap().gone);
    assert!(a.world.anims.iter().find(|o| o.player.name == "feather").unwrap().gone);
    assert_eq!(a.world.items.find("Connor", "INVITEM_Crystal").is_some(), true);
}

#[test]
fn scale_dish_play_once_root_motion_accumulates_to_level_on_balance() {
    let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], []);
    let make_mov = |name: &str, speed: f32, cut_short: bool, dz_per_frame: f32| {
        let mut steps = vec![crate::door::identity(); 11];
        for s in steps.iter_mut().skip(1) {
            s.p = [0.0, 0.0, dz_per_frame];
        }
        crate::door::DoorMovement {
            name: name.into(),
            shape: String::new(),
            start: 0.0,
            speed,
            repeat: false,
            cut_short,
            play_time: 0.5,
            frame_steps: steps,
            first_in_file: true,
            frame_parts: Vec::new(),
            cues: Vec::new(),
            transitions: Vec::new(),
        }
    };
    let mut player = NamedAnimPlayer::new(
        "scalelt",
        vec![
            make_mov("stop", 0.0, true, 0.0),
            make_mov("leftonly", 1.0, false, -35.0),
            make_mov("rightbalance", 1.0, false, 35.0),
        ],
        0,
        Placement::at([220_450.0, 49_140.0, 5310.0]),
    );
    assert!(player.has_play_once_only_root_motion());
    player.loops_move_base = true;
    a.world.known.insert("scalelt".into());
    a.world.objects.push(ActiveObject {
        player,
        script: None,
        bounds: None,
        collision_type: 33,
        collision_mask: 4,
        accepts_inventory: None,
        accept_all_items: false,
        too_far_away_action: 0,
        do_not_point_at: true,
        hidden: false,
        gone: false,
        delete_when_done: false,
    });

    // Tilt left: moves down by 10 * -35 = -350 (5310 -> 4960).
    assert_eq!(a.test_command("sendEvent 0 scalelt KQAnimPlayEvent leftonly", "t").as_deref(), Some("0"));
    for _ in 0..15 {
        a.update();
    }
    let z_tilted = a.world.objects[0].player.base.position[2];
    assert!((z_tilted - 4960.0).abs() < 0.01, "expected 4960 after leftonly, got {z_tilted}");

    // Balance from right: moves up by 10 * +35 = +350 (4960 -> 5310, level).
    assert_eq!(a.test_command("sendEvent 0 scalelt KQAnimPlayEvent rightbalance", "t").as_deref(), Some("0"));
    for _ in 0..15 {
        a.update();
    }
    let z_balanced = a.world.objects[0].player.base.position[2];
    assert!((z_balanced - 5310.0).abs() < 0.01, "expected 5310 after rightbalance, got {z_balanced}");
    assert!((a.world.objects[0].player.placement().position[2] - 5310.0).abs() < 0.01);
}

#[test]
fn pressure_plate_rock_and_portal_trap_mask_survive_save_reload_and_pickup_releases_plate() {
    use crate::trap::TrapSettings;
    let triptrp2_cs = "\
if test $2 == On
    KQObject::collision portrap2 +4
    set Plate::State down
else if test $2 == Off
    KQObject::collision portrap2 -4
    set Plate::State up
endif
endif
";
    let make_world = || {
        let mut a = Active::new(
            Vars::default(),
            vec![],
            vec![],
            ["Connor".to_string()],
            [("triptrp2.cs".into(), triptrp2_cs.as_bytes().to_vec())],
        );
        a.world.items = crate::item::Items::new(
            crate::item::tests::types(),
            [("crystl.kqs".into(), [-50.0, -50.0, 0.0], [50.0, 50.0, 100.0])],
        );
        a.add_traps([
            Trap::new(TrapSettings {
                name: "triptrp2".into(),
                position: [113_992.0, 95_925.0, 25.0],
                rotation: crate::trap::IDENTITY_ROTATION,
                min: [-250.0, -250.0, 25.0],
                max: [250.0, 250.0, 500.0],
                script: Some("triptrp2.cs".into()),
                mask: 519,
                trap_type: 0,
                inner_percent: None,
                lookup_call: false,
                spirit_damage: None,
            }),
            Trap::new(TrapSettings {
                name: "portrap2".into(),
                position: [61_253.0, 92_402.0, 1609.0],
                rotation: crate::trap::IDENTITY_ROTATION,
                min: [0.0, -1000.0, 0.0],
                max: [250.0, 1000.0, 2000.0],
                script: None,
                mask: 0,
                trap_type: 0,
                inner_percent: None,
                lookup_call: false,
                spirit_damage: None,
            }),
        ]);
        a
    };

    // 1. Drop an item onto triptrp2 -> On fires, portrap2 mask becomes 4.
    let mut a = make_world();
    assert_eq!(a.command_event("KQMonster::inventory world Crystal 1 113992 95925 60 0 0 0", "t").as_deref(), Some("0"));
    a.update();
    assert_eq!(a.scripts.vars.get("Plate::State"), Some("down"));
    assert_eq!(a.world.traps[1].settings.mask, 4, "portrap2 mask enabled by triptrp2 On");
    let rock_name = a.world.world_items()[0].name.clone();
    assert_eq!(a.world.traps[0].inside, vec![rock_name.clone()]);

    // 2. Capture save state.
    let saved_items = a.world.world_items();
    let saved_masks = a.world.kept_trap_masks();
    let saved_visitors = a.world.kept_trap_visitors();
    assert_eq!(saved_masks, vec![("portrap2".into(), 4)]);
    assert_eq!(saved_visitors, vec![("triptrp2".into(), vec![rock_name.clone()])]);

    // 3. Reload into a fresh world (portrap2 starts with mask 0, triptrp2 starts empty).
    let mut b = make_world();
    for item in saved_items {
        b.world.known.insert(item.name.to_ascii_lowercase());
        b.world.items.objects.push(item);
    }
    b.world.apply_trap_masks(&saved_masks);
    b.world.apply_pending_trap_visitors(&saved_visitors);

    // Portal trap mask is restored immediately; rock silently rehydrated into inside (no duplicate On).
    assert_eq!(b.world.traps[1].settings.mask, 4, "portrap2 mask must survive reload");
    assert!(b.world.traps[0].pending_trapped.is_empty(), "rock must be rehydrated out of pending_trapped");
    assert_eq!(b.world.traps[0].inside, vec![rock_name.clone()], "rock must be in live inside list");
    assert_eq!(b.scripts.vars.get("Plate::State"), None, "silent rehydration must not re-fire On");

    // 4. Pick up the rock -> triptrp2 Off fires, portrap2 mask returns to 0, plate rises.
    b.click(&rock_name, [113_992.0, 95_500.0, 60.0], 2350.0, None);
    b.update();
    assert!(b.world.traps[0].inside.is_empty(), "triptrp2 inside list empty after pickup");
    assert_eq!(b.scripts.vars.get("Plate::State"), Some("up"), "picking up rock must fire triptrp2 Off");
    assert_eq!(b.world.traps[1].settings.mask, 0, "triptrp2 Off must clear portrap2 mask");
}

#[test]
fn girltrap_fires_cue_302_and_frees_girl_when_bumper_overlaps_and_box_pushed_out() {
    use crate::trap::TrapSettings;
    let girltrap_cs = "\
if test $2 == Cue
    if test $3 == 302
        if test $4 == girlbx.02
            checkDistance girltrap girlbx.02 3200
            if test $Console::Return == 0
                set DeadCity::Girl::free 1
            endif
        endif
    endif
endif
";
    let mut a = Active::new(
        Vars::default(),
        vec![],
        vec![],
        ["Connor".to_string()],
        [("girltrap.cs".into(), girltrap_cs.as_bytes().to_vec())],
    );
    a.add_traps([Trap::new(TrapSettings {
        name: "girltrap".into(),
        position: [66_000.0, 66_500.0, 864.0],
        rotation: crate::trap::IDENTITY_ROTATION,
        min: [0.0, -1000.0, 0.0],
        max: [3000.0, 1000.0, 1000.0],
        script: Some("girltrap.cs".into()),
        mask: 1,
        trap_type: 0,
        inner_percent: None,
        lookup_call: false,
        spirit_damage: None,
    })]);

    // Static bumper enters the collision world overlapping girltrap (traps.md rule 8b).
    let bump_min = [-1000.0, -250.0, 0.0];
    let bump_max = [1000.0, 250.0, 2500.0];
    let bump_balls = crate::collide::BallStack::from_box(bump_min, bump_max);
    a.object_moved(&crate::trap::Visitor {
        name: "girlbump.01",
        collision_type: 1,
        from: [66_703.0, 65_300.0, 900.0],
        position: [66_703.0, 65_300.0, 900.0],
        min: bump_min,
        max: bump_max,
        balls: &bump_balls,
    });

    // girlbx.02 enters girltrap (overlapping).
    let bx_min = [-900.0, -460.0, 0.0];
    let bx_max = [880.0, 450.0, 1790.0];
    let bx_balls = crate::collide::BallStack::from_box(bx_min, bx_max);
    a.object_moved(&crate::trap::Visitor {
        name: "girlbx.02",
        collision_type: 0x1101,
        from: [66_339.0, 66_605.0, 889.0],
        position: [66_339.0, 66_605.0, 889.0],
        min: bx_min,
        max: bx_max,
        balls: &bx_balls,
    });
    assert_eq!(a.world.traps[0].inside, vec!["girlbump.01", "girlbx.02"]);

    // Pushing girlbx.02 past 3200 units fires Cue 302 (since girlbump.01 stays inside) and frees the girl.
    let pushed_to = [69_935.0, 66_363.0, 889.0];
    a.world.pushed_places.insert("girlbx.02".into(), Placement::at(pushed_to));
    a.object_moved(&crate::trap::Visitor {
        name: "girlbx.02",
        collision_type: 0x1101,
        from: [69_900.0, 66_363.0, 889.0],
        position: pushed_to,
        min: bx_min,
        max: bx_max,
        balls: &bx_balls,
    });
    assert_eq!(a.world.traps[0].inside, vec!["girlbump.01"]);
    assert_eq!(a.scripts.vars.get("DeadCity::Girl::free"), Some("1"));
}

#[test]
fn still_gravity_copy_sclfthr_lands_on_and_rides_moving_scale_dish() {
    use crate::collide::{BoxCollider, ColliderKind};
    let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], []);
    a.world.set_templates([(
        "sclfthr.kq".to_string(),
        Template {
            name: "sclfthr".into(),
            script: None,
            placement: Placement::at([0.0; 3]),
            kind: TemplateKind::Still {
                bounds: Some(([-130.0, -410.0, 0.0], [140.0, -290.0, 40.0])),
                collision_type: 33,
                gravity: Some(StillGravity {
                    collision_mask: 5,
                    keep_on_ground: 1,
                    step_up: 300.0,
                    step_down: 300.0,
                }),
            },
            dithered: 0,
            class: "KQAnimObject".into(),
        },
    )]);

    // Spawn sclfthr above the dish at z = 3760 (dish top at z = 3355).
    assert_eq!(a.test_command("loadKQ sclfthr.kq @ 220450 49140 5310 0 0 -1.57", "t").as_deref(), Some("0"));
    assert_eq!(a.test_command("move NoName0 3 0 -2350 -1550", "t").as_deref(), Some("0"));

    let make_dish = |z: f32| BoxCollider {
        name: "scalert".into(),
        min: [-500.0, -500.0, -100.0],
        max: [500.0, 500.0, 0.0],
        placement: Placement::at([220_450.0, 46_790.0, z]),
        kind: ColliderKind { collision_type: 33, collision_mask: 4, ball_stack: false, keep_on_ground: false },
    };

    // Gravity drops sclfthr onto the dish at z = 3355.
    let dish = [make_dish(3355.0)];
    for _ in 0..20 {
        a.world.still_movers_gravity(&SpiritFlatGround, &[], &dish);
    }
    let z_landed = a.world.still_movers[0].2.position[2];
    assert!((z_landed - 3380.0).abs() < 30.0, "expected sclfthr resting on dish (~3380), got {z_landed}");

    // Dish falls by 200 units -> sclfthr follows down.
    let dish_low = [make_dish(3155.0)];
    for _ in 0..10 {
        a.world.still_movers_gravity(&SpiritFlatGround, &[], &dish_low);
    }
    let z_low = a.world.still_movers[0].2.position[2];
    assert!((z_low - 3180.0).abs() < 30.0, "expected sclfthr to fall with dish (~3180), got {z_low}");

    // Dish rises by 200 units -> step_up (300) lifts sclfthr back up.
    for _ in 0..10 {
        a.world.still_movers_gravity(&SpiritFlatGround, &[], &dish);
    }
    let z_risen = a.world.still_movers[0].2.position[2];
    assert!((z_risen - 3380.0).abs() < 30.0, "expected sclfthr to rise with dish (~3380), got {z_risen}");
    assert!((a.world.clickables[0].placement.position[2] - z_risen).abs() < 0.01);
}

#[test]
fn dormant_load_kq_activates_character_synchronously_for_same_script_set_state() {
    use crate::door::{identity, DoorMovement};
    let mv = |name: &str, repeat: bool, cut_short: bool, play_time: f32| DoorMovement {
        name: name.to_string(),
        shape: String::new(),
        start: 0.0,
        speed: 1.0,
        repeat,
        cut_short,
        play_time,
        frame_steps: vec![identity(); 4],
        first_in_file: true,
        frame_parts: Vec::new(),
        cues: Vec::new(),
        transitions: Vec::new(),
    };
    let icelord_cs = "if test $2 == Cue\n if test $3 == 201\n  loadKQ lucreto.kq\n  KQMonster::setState Lucreto Special appear\n endif\nendif\n";
    let lucreto_cs = "if test $2 == EndLoop\n if test $3 == appear\n  set Ice::LucretoAppeared 1\n endif\nendif\n";
    let mut a = Active::new(
        Vars::default(),
        vec![],
        vec![],
        ["Connor".to_string()],
        [
            ("icelord.cs".to_string(), icelord_cs.as_bytes().to_vec()),
            ("lucreto.cs".to_string(), lucreto_cs.as_bytes().to_vec()),
        ],
    );
    let mut ch = crate::character::Character::new(false, 32, 0.0, false, true, false, 7);
    ch.in_range = true;
    let lucreto = AnimObject {
        player: NamedAnimPlayer::new("Lucreto", vec![mv("stop", true, true, 1.0), mv("appear", false, false, 0.2)], 0, Placement::at([271_028.0, 498_616.0, 31_641.0])),
        script: Some("lucreto.cs".to_string()),
        gone: false,
        character: Some(Box::new(ch)),
        translucency: None,
        boulder: None,
        lava_tile: None,
        push_tile: None,
    };
    a.set_dormant([("lucreto.kq".to_string(), "Lucreto".to_string(), Some("lucreto.cs".to_string()))]);
    a.set_dormant_anims([lucreto]);
    a.world.characters_in_range.insert("lucreto".to_string());
    a.world.characters_in_range.insert("icelord".to_string());
    a.world.queue.send(a.world.now(), 0.0, "Icelord", "KQCueEvent", &["201".into(), "0".into()], "test");
    a.world.anims.push(AnimObject {
        player: NamedAnimPlayer::new("Icelord", vec![mv("stop", true, true, 1.0)], 0, Placement::at([271_028.0, 498_616.0, 31_641.0])),
        script: Some("icelord.cs".to_string()),
        gone: false,
        character: Some(Box::new(crate::character::Character::new(false, 32, 0.0, false, true, false, 8))),
        translucency: None,
        boulder: None,
        lava_tile: None,
        push_tile: None,
    });
    a.world.known.insert("icelord".to_string());

    // One update delivers Cue 201 to Icelord -> loadKQ lucreto.kq + setState Lucreto Special appear.
    a.update();
    let idx = a.world.character_index("Lucreto").expect("Lucreto should be live synchronously");
    assert_eq!(a.world.anims[idx].character.as_ref().unwrap().state, crate::character::State::Special);
    assert_eq!(a.world.anims[idx].player.movement_name(), "appear");
    assert!(a.world.log.iter().all(|l| !l.contains("stub (later milestone, nothing done): KQMonster::setState Lucreto Special appear")));

    // Viewer calls `loaded("Lucreto")` in `apply_loads` after handing it over;
    // then stepping past appear's 0.2 s play_time emits EndLoop appear to lucreto.cs.
    a.loaded("Lucreto");
    for _ in 0..8 {
        a.update();
    }
    assert_eq!(a.scripts.vars.get("Ice::LucretoAppeared"), Some("1"), "log={:?}", a.world.log);
}

#[test]
fn change_anm_file_replaces_list_immediately_without_interrupting_current_movement_q214() {
    use crate::door::{identity, DoorMovement};
    let mv = |name: &str, repeat: bool, cut_short: bool, play_time: f32| DoorMovement {
        name: name.to_string(),
        shape: String::new(),
        start: 0.0,
        speed: 1.0,
        repeat,
        cut_short,
        play_time,
        frame_steps: vec![identity(); 4],
        first_in_file: true,
        frame_parts: Vec::new(),
        cues: Vec::new(),
        transitions: Vec::new(),
    };
    let script = "if test $2 == EndLoop\n if test $3 == up\n  set Ice::UpEnded 1\n  set Ice::UpAnim $1\n endif\n if test $3 == draw\n  set Ice::DrawEnded 1\n endif\nendif\n";
    let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], [("icelord.cs".to_string(), script.as_bytes().to_vec())]);
    a.world.alt_anms.insert("ilotalk1.anm".to_string(), vec![mv("stop", true, true, 1.0), mv("down", false, false, 0.2), mv("up", false, false, 0.2)]);
    a.world.alt_anms.insert("ilotalk2.anm".to_string(), vec![mv("stop", true, true, 1.0), mv("stand", false, false, 0.2)]);
    a.world.alt_anms.insert("ilotalk3.anm".to_string(), vec![mv("stop", true, true, 1.0), mv("draw", false, false, 0.2), mv("done", false, false, 0.2)]);
    a.world.alt_anms.insert("icelord.anm".to_string(), vec![mv("stop", true, true, 1.0), mv("attack", false, false, 0.2)]);
    a.world.alt_anms.insert("temp.anm".to_string(), vec![mv("tmp0", false, false, 0.2)]);

    let mut ch = crate::character::Character::new(false, 32, 0.0, false, true, false, 9);
    ch.in_range = true;
    a.world.characters_in_range.insert("icelord".to_string());
    let mut start_player = NamedAnimPlayer::new("Icelord", vec![mv("stop", true, true, 1.0), mv("draw", false, false, 0.2), mv("done", false, false, 0.2)], 0, Placement::at([0.0; 3]));
    start_player.loops_move_base = true;
    a.add_anims([AnimObject {
        player: start_player,
        script: Some("icelord.cs".to_string()),
        gone: false,
        character: Some(Box::new(ch)),
        translucency: None,
        boulder: None,
        lava_tile: None,
        push_tile: None,
    }]);

    // 1. Immediate replacement of `movements` without interrupting `stop`,
    //    so `setState Special down` finds `down` in ilotalk1.anm.
    assert_eq!(a.test_command("KQMonster::changeAnmFile Icelord ilotalk1.anm", "t").as_deref(), Some("0"));
    {
        let il = &a.world.anims[0];
        let c = il.character.as_ref().unwrap();
        assert_eq!(c.changed_anm_file.as_deref(), Some("ilotalk1.anm"));
        assert_eq!(il.player.movement_name(), "stop");
        assert!(il.player.detached_current.is_some());
        assert_eq!(c.displayed_anm_file(&il.player), None);
        assert!(il.player.movements.iter().any(|m| m.name == "down"));
        assert!(il.player.loops_move_base);
    }
    assert_eq!(a.test_command("KQMonster::setState Icelord Special down", "t").as_deref(), Some("0"));
    {
        let il = &a.world.anims[0];
        let c = il.character.as_ref().unwrap();
        assert_eq!(il.player.movement_name(), "down");
        assert_eq!(il.player.current, 1);
        assert!(il.player.detached_current.is_none());
        assert_eq!(c.displayed_anm_file(&il.player), Some("ilotalk1.anm"));
        assert!(il.player.loops_move_base, "Character must keep loops_move_base = true after changeAnmFile");
    }

    // 2. Non-interruptable `up` -> `changeAnmFile ilotalk2.anm` keeps playing `up`
    //    via detached_current, reports EndLoop up, then switches display to ilotalk2.anm on Stop.
    assert_eq!(a.test_command("KQMonster::setState Icelord Special up", "t").as_deref(), Some("0"));
    assert_eq!(a.test_command("KQMonster::changeAnmFile Icelord ilotalk2.anm", "t").as_deref(), Some("0"));
    {
        let il = &a.world.anims[0];
        let c = il.character.as_ref().unwrap();
        assert_eq!(il.player.movement_name(), "up");
        assert!(il.player.detached_current.is_some());
        assert_eq!(c.changed_anm_file.as_deref(), Some("ilotalk2.anm"));
        assert_eq!(c.displayed_anm_file(&il.player), Some("ilotalk1.anm"));
        assert!(il.player.movements.iter().any(|m| m.name == "stand"));
    }
    for _ in 0..8 {
        a.update();
    }
    assert_eq!(a.scripts.vars.get("Ice::UpEnded"), Some("1"));
    {
        let il = &a.world.anims[0];
        let c = il.character.as_ref().unwrap();
        assert!(il.player.detached_current.is_none());
        assert_eq!(c.displayed_anm_file(&il.player), Some("ilotalk2.anm"));
        assert_eq!(il.player.movement_name().to_ascii_lowercase(), "stop");
        assert!(il.player.movements.iter().any(|m| m.name == "stand"));
        assert!(il.player.loops_move_base, "Character must keep loops_move_base = true after changeAnmFile");
    }

    // 3. Three-line grate.cs pattern: changeAnmFile ilotalk3.anm -> setState Special draw -> changeAnmFile icelord.anm.
    assert_eq!(a.test_command("KQMonster::changeAnmFile Icelord ilotalk3.anm", "t").as_deref(), Some("0"));
    assert_eq!(a.test_command("KQMonster::setState Icelord Special draw", "t").as_deref(), Some("0"));
    assert_eq!(a.test_command("KQMonster::changeAnmFile Icelord icelord.anm", "t").as_deref(), Some("0"));
    {
        let il = &a.world.anims[0];
        let c = il.character.as_ref().unwrap();
        assert_eq!(c.changed_anm_file.as_deref(), Some("icelord.anm"));
        assert_eq!(c.displayed_anm_file(&il.player), Some("ilotalk3.anm"));
        assert_eq!(il.player.movement_name(), "draw");
        assert!(il.player.detached_current.is_some());
    }
    for _ in 0..8 {
        a.update();
    }
    assert_eq!(a.scripts.vars.get("Ice::DrawEnded"), Some("1"));
    {
        let il = &a.world.anims[0];
        let c = il.character.as_ref().unwrap();
        assert!(il.player.detached_current.is_none());
        assert_eq!(c.changed_anm_file.as_deref(), Some("icelord.anm"));
        assert_eq!(c.displayed_anm_file(&il.player), Some("icelord.anm"));
        assert_eq!(il.player.movement_name().to_ascii_lowercase(), "stop");
        assert!(il.player.movements.iter().any(|m| m.name == "attack"));
        assert!(il.player.loops_move_base, "Character must keep loops_move_base = true after changeAnmFile to icelord.anm");
    }

    // 4. While a temporary AnimListOn list is active, changeAnmFile updates the
    //    saved fallback list without disturbing the temporary movement.
    assert_eq!(a.test_command("KQMonster::setState Icelord Special AnimList=temp.anm,AnimListOn,tmp0", "t").as_deref(), Some("0"));
    assert_eq!(a.test_command("KQMonster::changeAnmFile Icelord ilotalk1.anm", "t").as_deref(), Some("0"));
    {
        let il = &a.world.anims[0];
        let c = il.character.as_ref().unwrap();
        assert_eq!(c.active_anim_list.as_deref(), Some("temp.anm"));
        assert_eq!(c.displayed_anm_file(&il.player), Some("temp.anm"));
        assert_eq!(il.player.movement_name(), "tmp0");
        assert_eq!(c.changed_anm_file.as_deref(), Some("ilotalk1.anm"));
    }
    for _ in 0..8 {
        a.update();
    }
    {
        let il = &a.world.anims[0];
        let c = il.character.as_ref().unwrap();
        assert_eq!(c.active_anim_list, None);
        assert_eq!(c.displayed_anm_file(&il.player), Some("ilotalk1.anm"));
        assert!(il.player.movements.iter().any(|m| m.name == "down"));
    }
}

#[test]
fn icelord_guard_uses_standard_walk_run_coin_across_seeds_q220() {
    use crate::character_ai::Ai;
    use crate::door::{identity, DoorMovement};
    use kq8_data::characters::{AiSettings, Wander};
    struct Flat;
    impl crate::connor_mover::GroundLookup for Flat {
        fn ground(&self, _x: f32, _y: f32) -> Option<(f32, [f32; 3])> {
            Some((0.0, [0.0, 0.0, 1.0]))
        }
    }
    let mv = |name: &str| DoorMovement {
        name: name.to_string(),
        shape: String::new(),
        start: 0.0,
        speed: 1.0,
        repeat: true,
        cut_short: true,
        play_time: 1.0,
        frame_steps: vec![identity(); 4],
        first_in_file: true,
        frame_parts: Vec::new(),
        cues: Vec::new(),
        transitions: Vec::new(),
    };
    let (mut saw_walk, mut saw_run) = (false, false);
    for seed in 0u64..32 {
        let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], []);
        a.world.connor_at = Some([0.0, 5000.0, 0.0]);
        let mut ch = crate::character::Character::new(false, 0x20, 0.0, false, false, false, seed);
        ch.in_range = true;
        ch.state = crate::character::State::Wait;
        let mut ai = Ai::new(
            AiSettings {
                wander: Wander::None,
                wanders: false,
                alarm_radius: 30_000.0,
                home_radius: 10_000.0,
                chase_radius: 30_000.0,
                attack_dist: 1_400.0,
                team: None,
                can_always_see: false,
                wander_and_stop: false,
                do_mode: 0,
                alarm_line: None,
                from: "test".to_string(),
            },
            [0.0; 3],
            1400.0,
            false,
        );
        ai.active = true;
        ai.alarmed = true;
        ai.sees = true;
        ai.checked = true;
        ai.react_at = 0.0;
        ai.chase_until = 10.0;
        ch.ai = Some(ai);
        a.world.characters_in_range.insert("icelord".to_string());
        a.add_anims([AnimObject {
            player: NamedAnimPlayer::new("Icelord", vec![mv("stop"), mv("walk"), mv("run")], 0, Placement::at([0.0; 3])),
            script: None,
            gone: false,
            character: Some(Box::new(ch)),
            translucency: None,
            boulder: None,
            lava_tile: None,
            push_tile: None,
        }]);
        a.world.characters_ai(&Flat, &[], &[]);
        let m = a.world.anims[0].player.movement_name();
        if m == "walk" {
            saw_walk = true;
        } else if m == "run" {
            saw_run = true;
        }
        if saw_walk && saw_run {
            break;
        }
    }
    assert!(saw_walk && saw_run, "expected both walk and run across seeds (walk={saw_walk}, run={saw_run})");
}

#[test]
fn set_dormant_does_not_hide_live_object_with_same_section_name_from_delete_object() {
    use crate::door::{identity, DoorMovement};
    let mv = DoorMovement {
        name: "stop".to_string(),
        shape: String::new(),
        start: 0.0,
        speed: 1.0,
        repeat: true,
        cut_short: true,
        play_time: 1.0,
        frame_steps: vec![identity(); 2],
        first_in_file: true,
        frame_parts: Vec::new(),
        cues: Vec::new(),
        transitions: Vec::new(),
    };
    let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], []);
    a.add_anims([AnimObject {
        player: NamedAnimPlayer::new("gwings", vec![mv], 0, Placement::at([275_419.0, 489_327.0, 36_766.0])),
        script: None,
        gone: false,
        character: None,
        translucency: None,
        boulder: None,
        lava_tile: None,
        push_tile: None,
    }]);
    // Register a dormant template (`gwings2.kq`) that shares section name `[gwings]`.
    a.set_dormant([("gwings2.kq".to_string(), "gwings".to_string(), None)]);
    assert_eq!(a.test_command("deleteObject gwings", "t").as_deref(), Some("0"));
    assert!(a.world.anims[0].gone, "live gwings AnimObject must be marked gone");
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::Delete { name, .. } if name.eq_ignore_ascii_case("gwings"))));
    assert!(a.world.log.iter().all(|l| !l.contains("doesn't exist")), "log={:?}", a.world.log);
}

#[test]
fn connor_cue_3456_speaks_barren_arrival_line() {
    let mut a = active("", &[]);
    let line = Line { tuple: Tuple::new(5000, 0, 0, 45, 1), talker: 4, raw: "([#]) Test arrival line.".into() };
    let file = MessageFile { kind: 0x0F, version: 5010, last_id: 0, lines: vec![line] };
    a.world.talk.book.add("data/Barren/English", file, 5000);
    a.world.talk.book.talkers = Talkers::parse(b"(define CONNOR 4)\n");
    a.world.talk.voices = Some(Box::new(|folder, t| Some(Voice { path: format!("{folder}/{}", t.voice_name()), seconds: 0.4, mouths: vec![] })));

    let now = a.world.now();
    a.world.queue.send(now, 0.0, "Connor", "KQCueEvent", &["3456".into()], "Teletrap.cs");
    a.update();

    let log = a.take_log().join("\n");
    assert!(log.contains("KQMonster::speak Connor to Connor: 5000 0 0 45 1"), "{log}");
    assert!(a.world.requests.iter().all(|r| !matches!(r, Request::ConnorAuto { .. })), "no turn expected");
    assert!(a.world.talk.ducking(), "normal sound fade (nofade = false) expected");
    assert!(a.world.talk.is_talking("Connor"));

    // Ignored when Connor is in a Talk state (talking.md rule 8, barren-startup.md rule 6).
    let mut b = active("", &[]);
    let line = Line { tuple: Tuple::new(5000, 0, 0, 45, 1), talker: 4, raw: "([#]) Test arrival line.".into() };
    let file = MessageFile { kind: 0x0F, version: 5010, last_id: 0, lines: vec![line] };
    b.world.talk.book.add("data/Barren/English", file, 5000);
    let conv_line = Line { tuple: Tuple::new(1000, 60, 0, 0, 1), talker: 9, raw: "Hm.".into() };
    b.world.talk.book.add("x", MessageFile { kind: 0x0F, version: 5010, last_id: 0, lines: vec![conv_line] }, 1000);
    b.world.talk.book.talkers = Talkers::parse(b"(define CONNOR 4)\n");
    b.world.talk.voices = Some(Box::new(|folder, t| Some(Voice { path: format!("{folder}/{}", t.voice_name()), seconds: 0.4, mouths: vec![] })));
    b.world.monsters.push(crate::world::Monster { name: "Bob".into(), position: [1000.0, 1000.0, 0.0], script: None, goodbye: None, welcome_back: None });
    b.world.known.insert("bob".into());
    b.test_command("KQConner::conversation Bob 1000 60 0 0 1 1 0", "test");
    let mut walker = crate::connor::Walker::new(0.0);
    b.conversation_tick(&mut walker, [1000.0, 1000.0, 100.0], Ok(()), false);
    assert!(b.world.connor_in_talk());

    let now = b.world.now();
    b.world.queue.send(now, 0.0, "Connor", "KQCueEvent", &["3456".into()], "Teletrap.cs");
    b.update();

    assert!(!b.world.talk.is_talking("Connor"), "should be ignored while Connor is in Talk state");
    let talk_log = b.world.talk.log.join("\n");
    assert!(talk_log.contains("ignored"), "{talk_log}");
}

#[test]
fn set_reloadable_live_allows_delete_and_reload_cycles_and_survives_prior_gone() {
    // Swamp weedtest.cs deletes startup-loaded WeedGarbledSound and reloads weedsnd.kq.
    let mut a = Active::new(Vars::default(), vec![], vec![], ["WeedGarbledSound".to_string()], []);
    a.set_reloadable_live([("weedsnd.kq".to_string(), "WeedGarbledSound".to_string(), None)]);

    for cycle in 1..=2 {
        assert_eq!(a.command_event("deleteObject WeedGarbledSound", "t").as_deref(), Some("0"), "cycle {cycle} delete");
        assert_eq!(a.command_event("exist WeedGarbledSound", "t").as_deref(), Some("1"), "cycle {cycle} exist after delete");
        a.world.requests.clear();
        assert_eq!(a.command_event("loadKQ weedsnd.kq", "t").as_deref(), Some("0"), "cycle {cycle} reload");
        assert!(!a.world.is_deleted("WeedGarbledSound"), "cycle {cycle} no longer deleted");
        assert_eq!(a.command_event("exist WeedGarbledSound", "t").as_deref(), Some("0"), "cycle {cycle} exist after reload");
        assert!(
            a.world.requests.iter().any(|r| matches!(r, Request::Load { file, name, .. } if file == "weedsnd.kq" && name == "WeedGarbledSound")),
            "cycle {cycle} Request::Load emitted: {:?}",
            a.world.requests
        );
    }

    // Save/load case: prior_gone already contains weedgarbledsound when set_reloadable_live runs.
    let mut b = Active::new(Vars::default(), vec![], vec![], ["WeedGarbledSound".to_string()], []);
    b.world.prior_gone.insert("weedgarbledsound".to_string());
    b.set_reloadable_live([("weedsnd.kq".to_string(), "WeedGarbledSound".to_string(), None)]);
    assert!(b.world.is_deleted("WeedGarbledSound"));
    assert_eq!(b.command_event("exist WeedGarbledSound", "t").as_deref(), Some("1"), "prior_gone makes exist return 1");
    assert_eq!(b.command_event("loadKQ weedsnd.kq", "t").as_deref(), Some("0"));
    assert!(!b.world.is_deleted("WeedGarbledSound"));
    assert_eq!(b.command_event("exist WeedGarbledSound", "t").as_deref(), Some("0"), "exist returns 0 after reload");
    assert!(
        b.world.requests.iter().any(|r| matches!(r, Request::Load { file, name, .. } if file == "weedsnd.kq" && name == "WeedGarbledSound")),
        "reload after prior_gone emits Request::Load: {:?}",
        b.world.requests
    );
}

#[test]
fn kept_states_preserves_character_collider_type_across_save_and_load() {
    use crate::door::{identity, DoorMovement};
    let make_mv = |name: &str| DoorMovement {
        name: name.to_string(),
        shape: String::new(),
        start: 0.0,
        speed: 1.0,
        repeat: true,
        cut_short: true,
        play_time: 1.0,
        frame_steps: vec![identity(); 2],
        first_in_file: true,
        frame_parts: Vec::new(),
        cues: Vec::new(),
        transitions: Vec::new(),
    };
    let mut ch = crate::character::Character::new(false, 0x10, 0.0, false, false, true, 0);
    ch.collision_type = 0xC021; // Swamp Whsprweeds (49185, includes clickable 0x20 bit).
    ch.collision_mask = 0x281f;
    let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], []);
    a.add_anims([AnimObject {
        player: NamedAnimPlayer::new("Whsprweeds", vec![make_mv("stop"), make_mv("staydown")], 0, Placement::at([190_454.0, 55_313.0, 6_120.0])),
        script: Some("weedtest.cs".into()),
        gone: false,
        character: Some(Box::new(ch)),
        translucency: None,
        boulder: None,
        lava_tile: None,
        push_tile: None,
    }]);

    // Move Whsprweeds to `staydown` (like saving while Connor is inside weedtrap).
    a.world.anims[0].player.start("staydown");
    let states = a.world.kept_states();
    let weed = states.iter().find(|s| s.name == "Whsprweeds").expect("Whsprweeds kept state");
    assert_eq!(weed.movement, "staydown");
    assert_eq!(weed.collision_type, Some(0xC021), "must preserve clickable 0xC021 instead of None/0x41");

    // Round-trip through save<N>.vol export/import.
    let mut kept_worlds = std::collections::BTreeMap::new();
    kept_worlds.insert(
        "swamp".to_string(),
        crate::save_game::KeptWorldSnapshot {
            gone: ["weedgarbledsound".to_string()].into_iter().collect(),
            states,
            ..Default::default()
        },
    );
    let snap = crate::save_game::SavedWorldSnapshot {
        world: "Swamp".into(),
        connor_at: None,
        connor_pos: Some(([190_000.0, 55_300.0, 6_120.0], 0.0)),
        connor_anim: None,
        camera: None,
        rope: None,
        rope_climb: None,
        active_talk: vec![],
        journey: crate::journey::Journey::take(&a.world, &a.scripts.vars, "Swamp"),
        kept_worlds,
        tile3: None,
    };
    let vol = crate::save_export::export_save_vol(&snap, "weed test", &[], None);
    let imported = crate::save_import::import_original_save(&vol, None).expect("import save vol");
    let sw = imported.kept_worlds.get("swamp").expect("swamp kept world");
    let re = sw.states.iter().find(|s| s.name.eq_ignore_ascii_case("Whsprweeds")).expect("Whsprweeds re-imported");
    assert_eq!(re.collision_type, Some(0xC021), "0xC021 must survive export/import");
    assert_ne!(re.collision_type.unwrap() & crate::click::CLICKABLE, 0, "clickable bit 0x20 must survive");
}

#[test]
fn alarm_line_speaks_once_and_respects_restore_alarm_spoken() {
    use crate::door::{identity, DoorMovement};
    let make_mv = |name: &str| DoorMovement {
        name: name.to_string(),
        shape: String::new(),
        start: 0.0,
        speed: 1.0,
        repeat: true,
        cut_short: true,
        play_time: 1.0,
        frame_steps: vec![identity(); 2],
        first_in_file: true,
        frame_parts: Vec::new(),
        cues: Vec::new(),
        transitions: Vec::new(),
    };
    // character-movement.md rule 23: Swamp/kq/swmpwich.kq (3000 4 0 24 1 2).
    let mut a = active("", &[]);
    let l1 = Line { tuple: Tuple::new(3000, 4, 0, 24, 1), talker: 9, raw: "Die, toad!!".into() };
    let l2 = Line { tuple: Tuple::new(3000, 4, 0, 24, 2), talker: 4, raw: "Not me, witch!".into() };
    a.world.talk.book.add("data/Swamp/English", MessageFile { kind: 0x0F, version: 5010, last_id: 0, lines: vec![l1, l2] }, 3000);
    a.world.talk.book.talkers = Talkers::parse(b"(define CONNOR 4)\n(define SWMPWICH 9)\n");
    a.world.talk.voices = Some(Box::new(|folder, t| Some(Voice { path: format!("{folder}/{}", t.voice_name()), seconds: 0.4, mouths: vec![] })));
    a.world.monsters.push(crate::world::Monster { name: "Swmpwich".into(), position: [0.0, 0.0, 0.0], script: None, goodbye: None, welcome_back: None });

    let mut ai_settings = kq8_data::characters::AiSettings::from_keys(
        &kq8_data::characters::CharacterKeys::from_section(
            &kq8_data::kq_text::parse(b"[Swmpwich]\nclassType=KQMonster\nalarmRadius=20000\nAlarmMsg=3000\nAlarmNoun=4\nAlarmVerb=0\nAlarmCase=24\nAlarmSeq=1\nAlarmEnd=2\n")[0],
        )
        .unwrap(),
    );
    ai_settings.alarm_radius = 20_000.0;
    let mut ch = crate::character::Character::new(false, 0x20, 0.0, false, false, true, 0);
    ch.bounds = Some(([-200.0, -200.0, 0.0], [200.0, 200.0, 1500.0]));
    ch.ai = Some(crate::character_ai::Ai::new(ai_settings, [0.0, 0.0, 0.0], 1000.0, false));
    a.add_anims([AnimObject {
        player: NamedAnimPlayer::new("Swmpwich", vec![make_mv("stop")], 0, Placement::at([0.0, 0.0, 0.0])),
        script: None,
        gone: false,
        character: Some(Box::new(ch)),
        translucency: None,
        boulder: None,
        lava_tile: None,
        push_tile: None,
    }]);
    a.world.connor_at = Some([0.0, 5000.0, 0.0]);
    a.world.characters_in_range.insert("swmpwich".into());

    // First alarm queues 3000 4 0 24 1..2 and records alarm_spoken.
    a.world.alarm(0, "test alarm 1", false, 1.0);
    assert!(a.world.alarm_spoken.contains("swmpwich"));
    assert!(a.world.anims[0].character.as_deref().unwrap().ai.as_ref().unwrap().alarm_spoken);
    let log1 = a.world.talk.log.join("\n");
    assert!(log1.contains("3000 4 0 24 1…2"), "{log1}");

    // Second alarm must NOT repeat the line.
    a.world.talk.log.clear();
    a.world.anims[0].character.as_deref_mut().unwrap().ai.as_mut().unwrap().alarmed = false;
    a.world.alarm(0, "test alarm 2", false, 2.0);
    assert!(a.world.talk.log.is_empty(), "alarm line must only speak once: {:?}", a.world.talk.log);

    // Restoring alarm_spoken before the first alarm suppresses it too.
    let mut b = active("", &[]);
    let l1 = Line { tuple: Tuple::new(3000, 4, 0, 24, 1), talker: 9, raw: "Die, toad!!".into() };
    let l2 = Line { tuple: Tuple::new(3000, 4, 0, 24, 2), talker: 4, raw: "Not me, witch!".into() };
    b.world.talk.book.add("data/Swamp/English", MessageFile { kind: 0x0F, version: 5010, last_id: 0, lines: vec![l1, l2] }, 3000);
    b.world.talk.book.talkers = Talkers::parse(b"(define CONNOR 4)\n(define SWMPWICH 9)\n");
    b.world.talk.voices = Some(Box::new(|folder, t| Some(Voice { path: format!("{folder}/{}", t.voice_name()), seconds: 0.4, mouths: vec![] })));
    b.world.monsters.push(crate::world::Monster { name: "Swmpwich".into(), position: [0.0, 0.0, 0.0], script: None, goodbye: None, welcome_back: None });
    let mut ai_settings = kq8_data::characters::AiSettings::from_keys(
        &kq8_data::characters::CharacterKeys::from_section(
            &kq8_data::kq_text::parse(b"[Swmpwich]\nclassType=KQMonster\nalarmRadius=20000\nAlarmMsg=3000\nAlarmNoun=4\nAlarmVerb=0\nAlarmCase=24\nAlarmSeq=1\nAlarmEnd=2\n")[0],
        )
        .unwrap(),
    );
    ai_settings.alarm_radius = 20_000.0;
    let mut ch = crate::character::Character::new(false, 0x20, 0.0, false, false, true, 0);
    ch.bounds = Some(([-200.0, -200.0, 0.0], [200.0, 200.0, 1500.0]));
    ch.ai = Some(crate::character_ai::Ai::new(ai_settings, [0.0, 0.0, 0.0], 1000.0, false));
    b.add_anims([AnimObject {
        player: NamedAnimPlayer::new("Swmpwich", vec![make_mv("stop")], 0, Placement::at([0.0, 0.0, 0.0])),
        script: None,
        gone: false,
        character: Some(Box::new(ch)),
        translucency: None,
        boulder: None,
        lava_tile: None,
        push_tile: None,
    }]);
    b.world.connor_at = Some([0.0, 5000.0, 0.0]);
    b.world.restore_alarm_spoken(&["Swmpwich".to_string()].into_iter().collect());
    b.world.alarm(0, "test alarm after load", false, 1.0);
    assert!(b.world.talk.log.is_empty(), "restored alarm_spoken must suppress line: {:?}", b.world.talk.log);
}

#[test]
fn ranged_monster_flees_on_must_flee_and_stops_at_far_enough_and_survives_save_load() {
    use crate::character::State;
    use crate::character_ai::Ai;
    use crate::door::{identity, DoorMovement};
    use crate::fight::Fight;
    use kq8_data::characters::{AiSettings, FightSettings};

    let make_mv = |name: &str| DoorMovement {
        name: name.to_string(),
        shape: String::new(),
        start: 0.0,
        speed: 1.0,
        repeat: true,
        cut_short: true,
        play_time: 1.0,
        frame_steps: vec![identity(); 2],
        first_in_file: true,
        frame_parts: Vec::new(),
        cues: Vec::new(),
        transitions: Vec::new(),
    };

    let mut a = active("", &[]);
    let ai_settings = AiSettings {
        wander: kq8_data::characters::Wander::None,
        wanders: false,
        alarm_radius: 9000.0,
        home_radius: 3000.0,
        chase_radius: 6000.0,
        attack_dist: 5000.0,
        team: None,
        can_always_see: false,
        wander_and_stop: false,
        do_mode: 1,
        alarm_line: None,
        from: "test".into(),
    };

    let fs = FightSettings {
        type_name: "slime".into(),
        stats: [100, 20, 20, 20, 5000],
        attack_delay: 1.5,
        ranged_weapon: Some("INVITEM_SlmSlime".into()),
        projectile: None,
        fire: false,
        drops: Vec::new(),
        attack_more: Some([0.4, 3.0]),
        dead_dts: None,
        ided_kqs: None,
        projd_kqs: None,
        ouch_sound: None,
        normal_react_percent: None,
        special_react_anim: None,
        special_react_percent: None,
        special_connor_react_anim: None,
        surprise_line: None,
        likely_to_flee: Some(0.75),
        must_flee: true,
        shoot_offsets: Vec::new(),
        from: "test".into(),
    };

    let mut ch = crate::character::Character::new(false, 0x20, 0.0, false, false, true, 0);
    ch.state = State::Wait;
    ch.bounds = Some(([-200.0, -200.0, 0.0], [200.0, 200.0, 1500.0]));
    let mut ai = Ai::new(ai_settings, [10_000.0, 10_000.0, 0.0], 1000.0, false);
    ai.active = true;
    ai.alarmed = true;
    ai.sees = true;
    ai.react_at = 0.0;
    ai.chase_until = 100.0;
    ch.ai = Some(ai);
    ch.fight = Some(Fight::new(fs));

    a.add_anims([AnimObject {
        player: NamedAnimPlayer::new(
            "slime1",
            vec![make_mv("stop"), make_mv("walk"), make_mv("run")],
            0,
            Placement::at([10_000.0, 10_000.0, 0.0]),
        ),
        script: None,
        gone: false,
        character: Some(Box::new(ch)),
        translucency: None,
        boulder: None,
        lava_tile: None,
        push_tile: None,
    }]);

    // Connor is straight south of slime1 (distance 1500 < 0.4 * 5000).
    a.world.connor_at = Some([10_000.0, 8_500.0, 0.0]);
    a.world.characters_in_range.insert("slime1".into());

    // Save/load round-trip preserves must_flee before fleeing begins.
    let saved = a.world.kept_must_flee();
    assert!(saved.contains("slime1"));
    a.world.anims[0].character.as_deref_mut().unwrap().fight.as_mut().unwrap().must_flee = false;
    a.world.restore_must_flee(&saved);
    assert!(a.world.anims[0].character.as_deref().unwrap().fight.as_ref().unwrap().must_flee);

    // Update at t=1.0: starts keeping distance, runs, clears must_flee, steers straight north (away from Connor).
    a.world.alarm_rules_for_test(0, 1.0);
    {
        let c = a.world.anims[0].character.as_deref().unwrap();
        let ai = c.ai.as_ref().unwrap();
        assert_eq!(c.state, State::Move);
        assert!(ai.keeping_distance);
        assert!(!c.fight.as_ref().unwrap().must_flee);
        assert_eq!(c.walk.steer, Some([10_000.0, 11_500.0]));
    }

    // While still closer than farEnough * attackDist (3.0 * 5000 = 15000), keeps fleeing.
    a.world.connor_at = Some([10_000.0, 0.0, 0.0]);
    a.world.alarm_rules_for_test(0, 1.1);
    {
        let c = a.world.anims[0].character.as_deref().unwrap();
        assert_eq!(c.state, State::Move);
        assert!(c.ai.as_ref().unwrap().keeping_distance);
        assert_eq!(c.walk.steer, Some([10_000.0, 20_000.0]));
    }

    // Once Connor is farther than 15000 (16000 away), stops and returns to Wait.
    a.world.connor_at = Some([10_000.0, -6_000.0, 0.0]);
    a.world.alarm_rules_for_test(0, 1.2);
    {
        let c = a.world.anims[0].character.as_deref().unwrap();
        assert_eq!(c.state, State::Wait);
        assert!(!c.ai.as_ref().unwrap().keeping_distance);
    }
}

#[test]
fn special_connor_react_anim_triggers_pullunder_without_cooldown() {
    use crate::door::{identity, DoorMovement};
    use crate::fight::{Fight, HitKind};
    use crate::stats::Stats;
    use kq8_data::characters::FightSettings;

    let make_mv = |name: &str| DoorMovement {
        name: name.to_string(),
        shape: String::new(),
        start: 0.0,
        speed: 1.0,
        repeat: true,
        cut_short: true,
        play_time: 1.0,
        frame_steps: vec![identity(); 2],
        first_in_file: true,
        frame_parts: Vec::new(),
        cues: Vec::new(),
        transitions: Vec::new(),
    };
    let make_fs = |special_connor: Option<&str>| FightSettings {
        type_name: "swmpbub".into(),
        stats: [100, 25, 0, 0, 0],
        attack_delay: 1.5,
        ranged_weapon: None,
        projectile: None,
        fire: false,
        drops: Vec::new(),
        attack_more: None,
        dead_dts: None,
        ided_kqs: None,
        projd_kqs: None,
        ouch_sound: None,
        normal_react_percent: None,
        special_react_anim: None,
        special_react_percent: None,
        special_connor_react_anim: special_connor.map(str::to_string),
        surprise_line: None,
        likely_to_flee: None,
        must_flee: false,
        shoot_offsets: Vec::new(),
        from: "test".into(),
    };

    let mut a = active("", &[]);
    let mut c_bub = crate::character::Character::new(false, 0x20, 0.0, false, false, true, 0);
    c_bub.fight = Some(Fight::new(make_fs(Some("pullunder"))));
    let mut c_norm = crate::character::Character::new(false, 0x20, 0.0, false, false, true, 0);
    c_norm.fight = Some(Fight::new(make_fs(None)));
    a.add_anims([
        AnimObject {
            player: NamedAnimPlayer::new("swmpbb2a", vec![make_mv("stop")], 0, Placement::at([0.0, 0.0, 0.0])),
            script: None,
            gone: false,
            character: Some(Box::new(c_bub)),
            translucency: None,
            boulder: None,
            lava_tile: None,
            push_tile: None,
        },
        AnimObject {
            player: NamedAnimPlayer::new("goblin1", vec![make_mv("stop")], 0, Placement::at([0.0, 0.0, 0.0])),
            script: None,
            gone: false,
            character: Some(Box::new(c_norm)),
            translucency: None,
            boulder: None,
            lava_tile: None,
            push_tile: None,
        },
    ]);

    let mut saw_pullunder = false;
    let mut saw_no_pullunder = false;
    for _ in 0..40 {
        a.world.connor_stats = Some(crate::world::ConnorStats { stats: Stats([10_000, 10, 0, 0, 0]), level: 1000 });
        a.world.requests.clear();
        a.world.hit_connor("swmpbb2a", 25, HitKind::Normal);
        let req = a.world.requests.pop().expect("ConnorHurt");
        match req {
            Request::ConnorHurt { roll_over, special, set_cooldown, .. } => {
                if roll_over {
                    assert_eq!(special.as_deref(), Some("pullunder"));
                    assert!(!set_cooldown, "pullunder must not set 2 s flinch cooldown when Connor has no specialReactAnim");
                    saw_pullunder = true;
                } else {
                    assert_eq!(special, None);
                    assert!(set_cooldown);
                    saw_no_pullunder = true;
                }
            }
            other => panic!("unexpected request: {other:?}"),
        }
    }
    assert!(saw_pullunder && saw_no_pullunder, "expected both pullunder and non-flinch rolls");

    a.world.connor_stats = Some(crate::world::ConnorStats { stats: Stats([10_000, 10, 0, 0, 0]), level: 1000 });
    a.world.requests.clear();
    a.world.hit_connor("goblin1", 25, HitKind::Normal);
    match a.world.requests.pop().expect("ConnorHurt") {
        Request::ConnorHurt { special, set_cooldown, .. } => {
            assert_eq!(special, None);
            assert!(set_cooldown);
        }
        other => panic!("unexpected request: {other:?}"),
    }
}

#[test]
fn force_evict_active_list_follows_q225_rules() {
    use crate::character_ai::Ai;
    use crate::door::{identity, DoorMovement};
    use kq8_data::characters::{AiSettings, Wander};
    let make_mv = |name: &str| DoorMovement {
        name: name.to_string(),
        shape: String::new(),
        start: 0.0,
        speed: 1.0,
        repeat: true,
        cut_short: true,
        play_time: 1.0,
        frame_steps: vec![identity(); 2],
        first_in_file: true,
        frame_parts: Vec::new(),
        cues: Vec::new(),
        transitions: Vec::new(),
    };
    let make_char = |name: &str, team: Option<&str>, pos: [f32; 3], attack_dist: f32| {
        let mut ch = crate::character::Character::new(false, 0x10, 0.0, false, false, true, 0);
        ch.state = crate::character::State::Wait;
        ch.bounds = Some(([-200.0, -200.0, 0.0], [200.0, 200.0, 1000.0]));
        ch.ai = Some(Ai::new(
            AiSettings {
                wander: Wander::None,
                wanders: false,
                alarm_radius: 5000.0,
                home_radius: 0.0,
                chase_radius: 0.0,
                attack_dist,
                team: team.map(str::to_string),
                can_always_see: true,
                wander_and_stop: false,
                do_mode: 0,
                alarm_line: None,
                from: "test".into(),
            },
            pos,
            1000.0,
            false,
        ));
        AnimObject {
            player: NamedAnimPlayer::new(name, vec![make_mv("stop")], 0, Placement::at(pos)),
            script: None,
            gone: false,
            character: Some(Box::new(ch)),
            translucency: None,
            boulder: None,
            lava_tile: None,
            push_tile: None,
        }
    };

    // Case 1: 6 non-team monsters fill MaxMonsters=6; distant non-team monster rejected;
    // force_evict evicts the first non-team entry (weed0).
    let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], []);
    a.world.max_monsters = 6;
    a.world.connor_at = Some([0.0, 0.0, 0.0]);
    for k in 0..6 {
        a.add_anims([make_char(&format!("weed{k}"), None, [10_000.0, 0.0, 0.0], 1250.0)]);
        a.world.characters_in_range.insert(format!("weed{k}"));
        a.world.join_active_pub(k, false, 0.0);
    }
    a.add_anims([make_char("swmpbb2a", None, [3_200.0, 0.0, 0.0], 3_000.0)]);
    a.world.characters_in_range.insert("swmpbb2a".into());

    a.world.join_active_pub(6, false, 1.0);
    assert!(!a.world.active_list.contains(&"swmpbb2a".to_string()), "non-team without force_evict must be rejected");
    assert_eq!(a.world.active_list.len(), 6);

    a.world.join_active_pub(6, true, 1.0);
    assert!(a.world.active_list.contains(&"swmpbb2a".to_string()), "force_evict must join");
    assert!(!a.world.active_list.contains(&"weed0".to_string()), "first non-team entry must be evicted");
    assert_eq!(a.world.active_list.len(), 6);

    // Case 2: All 6 active entries have a team. Non-team force_evict is rejected;
    // a team member still joins (exceeding MaxMonsters).
    let mut b = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], []);
    b.world.max_monsters = 6;
    b.world.connor_at = Some([0.0, 0.0, 0.0]);
    for k in 0..6 {
        b.add_anims([make_char(&format!("guard{k}"), Some("alpha"), [5_000.0, 0.0, 0.0], 1250.0)]);
        b.world.characters_in_range.insert(format!("guard{k}"));
        b.world.join_active_pub(k, false, 0.0);
    }
    b.add_anims([make_char("solo", None, [1_000.0, 0.0, 0.0], 1250.0)]);
    b.add_anims([make_char("teammate", Some("beta"), [8_000.0, 0.0, 0.0], 1250.0)]);

    b.world.join_active_pub(6, true, 1.0);
    assert!(!b.world.active_list.contains(&"solo".to_string()), "non-team cannot join when all active have teams");
    assert_eq!(b.world.active_list.len(), 6);

    b.world.join_active_pub(7, false, 1.0);
    assert!(b.world.active_list.contains(&"teammate".to_string()), "team member joins even exceeding MaxMonsters");
    assert_eq!(b.world.active_list.len(), 7);
}

#[test]
fn laid_line_mask_skips_default_characters_and_blocks_bit_0x1_q170() {
    use crate::collide::CylinderCollider;
    use crate::connor_mover::MoverWorld;
    struct FlatFloor;
    impl crate::connor_mover::GroundLookup for FlatFloor {
        fn ground(&self, _x: f32, _y: f32) -> Option<(f32, [f32; 3])> {
            Some((0.0, [0.0, 0.0, 1.0]))
        }
    }
    let g = FlatFloor;
    let make_cc = |name: &str, ctype: u32| CylinderCollider {
        name: name.to_string(),
        position: [500.0, 0.0, 0.0],
        collision_type: ctype,
        collision_mask: 0x1F,
        radius: 200.0,
        height: 2000.0,
    };
    let mut scene = crate::connor_mover::Scene::new(&g, &[], &[]);
    // Default character (0x42) does NOT block LAID_LINE_MASK (0x1 | 0x8).
    let chars_42 = vec![make_cc("goblin", 0x42)];
    scene.characters = &chars_42;
    assert_eq!(
        scene.line_blocked([0.0, 0.0, 1000.0], [1000.0, 0.0, 1000.0], crate::fight::LAID_LINE_MASK, "dead"),
        None,
        "default 0x42 character must not block laid weapon line test (Q170)"
    );
    // Character/object with bit 0x1 (e.g. 0x41) DOES block.
    let chars_41 = vec![make_cc("sprigan2", 0x41)];
    scene.characters = &chars_41;
    assert!(
        scene.line_blocked([0.0, 0.0, 1000.0], [1000.0, 0.0, 1000.0], crate::fight::LAID_LINE_MASK, "dead").is_some(),
        "0x41 character/object must block laid weapon line test (Q170)"
    );
    // Dying character itself is excluded even with bit 0x1.
    assert_eq!(
        scene.line_blocked([0.0, 0.0, 1000.0], [1000.0, 0.0, 1000.0], crate::fight::LAID_LINE_MASK, "sprigan2"),
        None,
        "dying character itself must be excluded"
    );
}

#[test]
fn surprise_line_fires_when_hit_unseen_with_20s_global_cooldown() {
    use crate::door::DoorMovement;
    use crate::fight::{Fight, HitKind};
    let make_mv = |name: &str| DoorMovement {
        name: name.to_string(),
        shape: String::new(),
        start: 0.0,
        speed: 1.0,
        repeat: true,
        cut_short: true,
        play_time: 1.0,
        frame_steps: vec![],
        first_in_file: true,
        frame_parts: vec![],
        cues: vec![],
        transitions: vec![],
    };
    let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], []);
    a.world.connor_at = Some([0.0, 0.0, 0.0]);
    let make_skel = |name: &str| {
        let mut ch = crate::character::Character::new(false, 0x10, 0.0, false, false, true, 1);
        ch.state = crate::character::State::Wait;
        ch.ai = Some(crate::character_ai::Ai::new(
            kq8_data::characters::AiSettings {
                wanders: false,
                alarm_radius: 1000.0,
                home_radius: 1000.0,
                chase_radius: 2000.0,
                attack_dist: 1000.0,
                team: None,
                can_always_see: false,
                wander_and_stop: false,
                wander: kq8_data::characters::Wander::None,
                do_mode: 0,
                alarm_line: None,
                from: "test".into(),
            },
            [0.0; 3],
            1000.0,
            false,
        ));
        ch.ai.as_mut().unwrap().sees = false;
        ch.fight = Some(Fight::new(kq8_data::characters::FightSettings {
            type_name: "skeleton".into(),
            stats: [100, 10, 0, 0, 50],
            attack_delay: 1.0,
            ranged_weapon: None,
            projectile: None,
            fire: false,
            drops: vec![],
            attack_more: None,
            dead_dts: None,
            ided_kqs: None,
            projd_kqs: None,
            ouch_sound: None,
            normal_react_percent: None,
            special_react_anim: None,
            special_react_percent: None,
            special_connor_react_anim: None,
            surprise_line: Some((kq8_data::msg::Tuple::new(2000, 65, 0, 98, 1), 4)),
            likely_to_flee: None,
            must_flee: false,
            shoot_offsets: vec![],
            from: "test".into(),
        }));
        AnimObject {
            player: NamedAnimPlayer::new(name, vec![make_mv("stop")], 0, Placement::at([0.0; 3])),
            script: None,
            gone: false,
            character: Some(Box::new(ch)),
            translucency: None,
            boulder: None,
            lava_tile: None,
            push_tile: None,
        }
    };
    a.add_anims([make_skel("skel1"), make_skel("skel2")]);
    // At t = 1.0 s (15 updates), first unseen hit fires a surprise line (seq 1..=4).
    a.world.updates = 15;
    a.world.hit_character(0, "Connor", 5, HitKind::Normal);
    assert_eq!(a.world.last_surprise_at, Some(1.0));
    assert!(a.world.fight_log.iter().any(|l| l.contains("hit unseen: surprise line 2000 65 0 98 ")));
    assert_eq!(a.world.fight_log.iter().filter(|l| l.contains("hit unseen: surprise line")).count(), 1);
    // At t = 10.0 s (within 20 s), second unseen hit on a DIFFERENT skeleton is suppressed.
    a.world.updates = 150;
    a.world.hit_character(1, "Connor", 5, HitKind::Normal);
    assert_eq!(a.world.last_surprise_at, Some(1.0));
    assert_eq!(a.world.fight_log.iter().filter(|l| l.contains("hit unseen: surprise line")).count(), 1);
    // At t = 21.0 s (20 s elapsed), cooldown expires and it fires again.
    a.world.updates = 315;
    a.world.hit_character(1, "Connor", 5, HitKind::Normal);
    assert_eq!(a.world.last_surprise_at, Some(21.0));
    assert_eq!(a.world.fight_log.iter().filter(|l| l.contains("hit unseen: surprise line")).count(), 2);
}
