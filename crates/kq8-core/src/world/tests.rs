#[test]
fn camera_numbers_are_read_as_c_atof() {
    // camera.md rule 4b (Q180).
    for (w, v) in [("-.6", -0.6), ("5.", 5.0), (".5", 0.5), ("  12abc", 12.0), ("abc", 0.0), ("-", 0.0), ("1e3", 1000.0), ("2e", 2.0), ("+7", 7.0), ("1.5e-1x", 0.15)] {
        assert!((c_atof(w) - v).abs() < 1e-9, "{w}: {}", c_atof(w));
    }
}

use super::*;
use crate::collide::BoxCollider;
use crate::door::{tests::test_door, DoorState};

/// Made-up scripts in the style of the door scripts (not copies).
const PLAIN: &str = "if test $2 == ConnorAction\n\tsendEvent 0 $1 KQDoorEvent 1\nendif\n";
const FRONT: &str = "if test $2 == ConnorAction\n  if test $Front::Entered == 0\n    KQMonster::speak Connor $1 1000 11 14 10 1 0\n    set Front::Entered 1\n  endif\n  sendEvent 0 $1 KQDoorEvent 1\nelse if test $2 == Open\n  echo opened $1\nendif\nendif\n";
const KEY: &str = "if test $2 == ConnorAction\n if test $4 == do\n  echo locked\n else if test $4 == INVITEM_Crystal\n  deleteObject $3\n  sendEvent 0 $1 KQDoorEvent 0\n  KQObject::collisionType $1 -32\n endif\n endif\nendif\n";
const SWITCH: &str = "if test $3 == do\n if test $Sw::On == true\n  sendEvent 0 $1 KQDoorEvent 1\n  set Sw::On false\n else\n  sendEvent 0 $1 KQDoorEvent 2\n  set Sw::On true\n endif\nendif\n";
const CUE: &str = "if test $2 == ConnorAction\n sendEvent .07 $1 KQCueEvent 1 0\nelse if test $2 == Cue\n echo cue $3 $4\nendif\nendif\n";

fn door_box() -> Option<([f32; 3], [f32; 3])> {
    Some(([-630.0, -190.0, 0.0], [600.0, -60.0, 1730.0]))
}

pub(super) fn active(script: &'static str, vars: &[(&str, &str)]) -> Active {
    let mut d = ActiveDoor {
        door: test_door(None),
        script: Some("door.cs".into()),
        bounds: door_box(),
        collision_type: 0x5021,
        collision_mask: 0,
        accepts_inventory: Some("crystal".into()),
        accept_all_items: false,
        too_far_away_action: 0,
        do_not_point_at: false,
        gone: false,
    };
    d.door.player.base = Placement::at([0.0; 3]);
    let mut v = Vars::default();
    for (k, val) in vars {
        v.set(k, val.to_string());
    }
    let mut a = Active::new(v, vec![d], vec![], ["Connor".to_string()], [("door.cs".to_string(), script.as_bytes().to_vec())]);
    a.world.items = crate::item::tests::items();
    a
}

#[test]
fn set_script_gives_the_new_script_init_at_once_and_none_calls_nothing() {
    // anim-scripts.md rule 33 (Q154).
    let mut d = active("", &[]).world.doors.remove(0);
    d.script = Some("door.cs".into());
    let name = d.door.name.clone();
    let scripts = [
        ("door.cs".to_string(), b"if test $2 == Init
 set D::init $1
endif
".to_vec()),
        ("new.cs".to_string(), b"if test $2 == Init
 set N::init $1
endif
".to_vec()),
        ("cmd.cs".to_string(), format!("KQObject::setScript {name} new.cs
set After $N::init
").into_bytes()),
        ("off.cs".to_string(), format!("KQObject::setScript {name} none
KQObject::setScript nobody new.cs
").into_bytes()),
    ];
    let mut a = Active::new(Vars::default(), vec![d], vec![], ["Connor".to_string()], scripts);
    a.start();
    assert_eq!(a.scripts.vars.get("D::init"), Some(name.as_str()));
    a.scripts.call("cmd.cs", &[], &mut a.world);
    // Inside the command: the next line already sees it.
    assert_eq!(a.scripts.vars.get("After"), Some(name.as_str()));
    assert_eq!(a.world.doors[0].script.as_deref(), Some("new.cs"));
    a.scripts.vars.set("N::init", "x".into());
    a.scripts.call("off.cs", &[], &mut a.world);
    assert_eq!((a.world.doors[0].script.as_deref(), a.scripts.vars.get("N::init")), (None, Some("x")));
}

#[test]
fn set_accepts_adds_to_what_the_door_takes() {
    let mut a = active(KEY, &[]);
    a.start();
    let coins = Item { object: "coins.1".into(), kind: "INVITEM_SilverCoins".into() };
    assert_eq!(a.click("Condoor", NEAR, 2350.0, Some(&coins)), ClickResult::Refused);
    a.world.sources.insert("s.cs".into(), b"KQObject::setAccepts Condoor silverCoins,LadyBell\nset R $Console::Return\nKQObject::setAccepts nobody all\n".to_vec());
    a.scripts.call("s.cs", &[], &mut a.world);
    assert_eq!(a.scripts.vars.get("R"), Some("0"));
    assert!(matches!(a.click("Condoor", NEAR, 2350.0, Some(&coins)), ClickResult::Script(_)));
    // The crystal from its file is still accepted (setAccepts adds).
    let crystal = Item { object: "c.1".into(), kind: "INVITEM_Crystal".into() };
    assert!(matches!(a.click("Condoor", NEAR, 2350.0, Some(&crystal)), ClickResult::Script(_)));
    let log = a.take_log().join("\n");
    assert!(log.contains("Condoor accepts INVITEM_Crystal"), "{log}");
    assert!(log.contains("now accepts INVITEM_Crystal,INVITEM_SilverCoins; skipped unknown [\"LadyBell\"]"), "{log}");
    assert!(log.contains("ERROR KQObject::setAccepts: unknown object"), "{log}");
}

/// Connor 1,000 in front of the door (in reach).
const NEAR: [f32; 3] = [0.0, -1190.0, 0.0];
const FAR: [f32; 3] = [0.0, -6000.0, 0.0];

fn state(a: &Active) -> DoorState {
    a.world.doors[0].door.state
}

#[test]
fn crosshair_reach_respects_collider_switch() {
    let mut a = active(FRONT, &[("Front::Entered", "0")]);
    a.switch_collider("ConDoor",false);
    assert_eq!(a.click_reach("condoor",NEAR,2350.0),None);
    a.switch_collider("condoor",true);
    assert_eq!(a.click_reach("ConDoor",NEAR,2350.0),Some(true));
}

#[test]
fn crosshair_reach_preview_does_not_activate_the_door() {
    let a = active(FRONT, &[("Front::Entered", "0")]);
    assert_eq!(a.click_reach("condoor", NEAR, 2350.0), Some(true));
    assert_eq!(a.click_reach("condoor", [100000.0; 3], 2350.0), Some(false));
    assert_eq!(a.click_reach("missing", NEAR, 2350.0), None);
    assert_eq!(a.scripts.vars.get("Front::Entered"), Some("0"));
}

#[test]
fn crosshair_reach_hides_safe_and_unsafe_swamp_tiles_only() {
    use crate::swamp_tile::{SwampTile, DEFAULT_DAM_FACTOR, CLASS};
    let mut a = active(FRONT, &[("Front::Entered", "0")]);
    for (name, safe) in [("tile02", true), ("tile00", false)] {
        let mut tile = Clickable::plain(name, CLASS, [-500.0; 3], [500.0; 3], Placement::at(NEAR), 0x4021);
        tile.script = safe.then(|| "fiensafe.cs".into());
        a.world.clickables.push(tile);
        if safe {
            assert!(a.click_reach(name, NEAR, 2350.0).is_some());
        }
        a.world.swamp_tiles.insert(name.into(), SwampTile::new(name, 1, DEFAULT_DAM_FACTOR));
        assert_eq!(a.click_reach(&name.to_ascii_uppercase(), NEAR, 2350.0), None);
        assert_eq!(a.click_reach(name, [100000.0; 3], 2350.0), None);
    }
    assert_eq!(a.click_reach("condoor", NEAR, 2350.0), Some(true));
}

#[test]
fn click_in_reach_opens_for_15_updates_then_open_and_a_second_click_keeps_it_open() {
    let mut a = active(FRONT, &[("Front::Entered", "0")]);
    let r = a.click("condoor", NEAR, 2350.0, None);
    assert_eq!(r, ClickResult::Script(vec!["Condoor".into(), "ConnorAction".into(), "do".into(), "do".into()]));
    assert_eq!(a.scripts.vars.get("Front::Entered"), Some("1"));
    // The event (delay 0) is handled in the same update.
    a.update();
    assert_eq!(state(&a), DoorState::Opening);
    let mut opening = 1;
    while state(&a) == DoorState::Opening {
        a.update();
        opening += 1;
    }
    assert_eq!((opening, state(&a)), (16, DoorState::Opened), "started in update 1, moved in 2..16");
    let log = a.take_log().join("\n");
    assert!(log.contains("KQDoorEvent 1 to Condoor"), "{log}");
    assert!(log.contains("script door.cs Condoor Open") && log.contains("echo opened Condoor"), "{log}");
    assert!(log.contains("cue 'playsound door4.aud' fires (sound started)"), "{log}");
    // sound.md rule 35: a placed one-shot at the door, 5,000 / 25,000.
    let door_at = a.world.doors[0].door.player.base.position;
    assert_eq!(a.world.sounds, [Start::placed_one_shot("door4.aud", door_at, "door Condoor cue".into())]);
    // Second click: script runs, event ignored, door stays open.
    a.click("Condoor", NEAR, 2350.0, None);
    a.update();
    assert_eq!(state(&a), DoorState::Opened);
    assert!(a.take_log().join("\n").contains("open: ignored while opened"));
}

/// Made-up door script that writes down every call.
const LISTEN: &str = "if test $2 == Init\n getEndLoop $1 $1 1\nendif\nif test $2 == ConnorAction\n sendEvent 0 $1 KQDoorEvent 1\nendif\nif test $2 == Open\n set D::Open yes\nendif\nif test $2 == EndLoop\n set D::End $3\nendif\nif test $2 == Cue\n set D::Cue $3 $4 $5\nendif\n";

#[test]
fn a_door_gets_end_loop_after_open_and_get_end_loop_relays() {
    let mut a = active(LISTEN, &[]);
    a.start();
    a.click("Condoor", NEAR, 2350.0, None);
    while state(&a) != DoorState::Opened {
        a.update();
    }
    // Open at once; EndLoop and the listener's cue go through the queue,
    // handled in the same update before drawing (anim-scripts.md rule 8,
    // Q119).
    assert_eq!(a.scripts.vars.get("D::Open"), Some("yes"));
    assert_eq!(a.scripts.vars.get("D::End"), Some("open"), "clicking.md rule 21: doors get EndLoop too");
    assert_eq!(a.scripts.vars.get("D::Cue"), Some("300 0 open"), "getEndLoop: Cue 300 0 <movement>");
    // getEndLoop ... 0 stops it; the door's own EndLoop stays.
    a.world.sources.insert("stop.cs".into(), b"getEndLoop Condoor Condoor 0\ngetEndLoop Condoor nobody 1\nset R $Console::Return\nsendEvent 0 Condoor KQCueEvent 500 0\nsendEvent 0 Condoor KQDoorEvent 0\n".to_vec());
    a.scripts.call("stop.cs", &[], &mut a.world);
    assert_eq!(a.scripts.vars.get("R"), Some("1"), "unknown object");
    a.scripts.vars.set("D::End", String::new());
    a.scripts.vars.set("D::Cue", String::new());
    for _ in 0..20 {
        a.update();
    }
    assert_eq!(state(&a), DoorState::Closed);
    assert_eq!(a.scripts.vars.get("D::End"), Some("close"));
    assert_eq!(a.scripts.vars.get("D::Cue"), Some("500 0"), "no EndLoop relay after getEndLoop 0, while cue 500 falls through (Q200 a)");
    let log = a.take_log().join("\n");
    assert!(log.contains("KQCueEvent 500 0 to Condoor"), "{log}");
}

#[test]
fn a_switched_off_collider_is_not_clicked_and_scripts_ask_for_the_reference_point() {
    let mut a = active(PLAIN, &[]);
    assert!(a.switch_collider("condoor", false));
    assert!(!a.switch_collider("Condoor", false), "no change");
    assert_eq!(a.pick([0.0, -5000.0, 1000.0], [0.0, 1.0, 0.0]), None);
    assert_eq!(a.click("Condoor", NEAR, 2350.0, None), ClickResult::Nothing);
    assert!(a.switch_collider("Condoor", true));
    assert!(a.pick([0.0, -5000.0, 1000.0], [0.0, 1.0, 0.0]).is_some());
    a.world.sources.insert("c.cs".into(), b"setActiveCamera 1\nmakeActive Condoor 1\nmakeActive nobody 1\nset R $Console::Return\nsetActiveCamera\nsetActiveCamera 0\n".to_vec());
    a.scripts.call("c.cs", &[], &mut a.world);
    assert_eq!(a.scripts.vars.get("R"), Some("1"), "unknown object");
    let r: Vec<String> = a.world.requests.iter().map(|r| format!("{r:?}")).collect();
    assert_eq!(r.len(), 3, "{r:?}");
    assert!(matches!(&a.world.requests[0], Request::ActiveCamera { camera: true, .. }));
    assert!(matches!(&a.world.requests[1], Request::MakeActive { name, on: true, .. } if name == "Condoor"));
    assert!(matches!(&a.world.requests[2], Request::ActiveCamera { camera: false, .. }));
    assert!(a.take_log().join("\n").contains("usage: setActiveCamera"));
}

#[test]
fn too_far_sends_nothing() {
    let mut a = active(PLAIN, &[]);
    assert_eq!(a.click("Condoor", FAR, 2350.0, None), ClickResult::TooFar);
    a.update();
    assert_eq!(state(&a), DoorState::Closed);
    assert!(a.world.queue.is_empty());
    // With tooFarAwayAction set the script gets TooFar TooFar.
    a.world.doors[0].too_far_away_action = 1;
    let r = a.click("Condoor", FAR, 2350.0, None);
    assert_eq!(r, ClickResult::Script(vec!["Condoor".into(), "ConnorAction".into(), "TooFar".into(), "TooFar".into()]));
}

#[test]
fn an_accepted_item_unlocks_and_makes_the_door_unclickable() {
    let mut a = active(KEY, &[]);
    let wrong = Item { object: "bread.1".into(), kind: "INVITEM_Bread".into() };
    assert_eq!(a.click("Condoor", NEAR, 2350.0, Some(&wrong)), ClickResult::Refused);
    let key = Item { object: "key.1".into(), kind: "INVITEM_Crystal".into() };
    a.click("Condoor", NEAR, 2350.0, Some(&key));
    a.update();
    assert_eq!(state(&a), DoorState::Opening, "KQDoorEvent 0 toggles a closed door open");
    assert_eq!(a.world.doors[0].collision_type, 0x5001);
    assert_eq!(a.click("Condoor", NEAR, 2350.0, None), ClickResult::Nothing, "-32: no longer clickable");
    assert_eq!(a.pick([0.0, -5000.0, 1000.0], [0.0, 1.0, 0.0]), None);
    let log = a.take_log().join("\n");
    // key.1 is only the test's hand item, not an object: clicking.md rule 22's error line.
    assert!(log.contains("deleteObject: Object \"key.1\" doesn't exist"), "{log}");
}

#[test]
fn a_switch_clicked_while_moving_gets_out_of_step() {
    // The edge case of doors.md: the variable flips on every click.
    let mut a = active(SWITCH, &[("Sw::On", "true")]);
    a.click("Condoor", NEAR, 2350.0, None);
    a.update();
    a.update();
    // Second click while it opens: the script asks to close (2), which
    // a moving door ignores, but the variable flips back to true.
    a.click("Condoor", NEAR, 2350.0, None);
    a.update();
    assert_eq!((state(&a), a.scripts.vars.get("Sw::On")), (DoorState::Opening, Some("true")));
    for _ in 0..20 {
        a.update();
    }
    // Opened, while the variable says "on" (as before the first click).
    assert_eq!((state(&a), a.scripts.vars.get("Sw::On")), (DoorState::Opened, Some("true")));
}

#[test]
fn a_cue_event_reaches_the_script_two_updates_later() {
    let mut a = active(CUE, &[]);
    a.click("Condoor", NEAR, 2350.0, None);
    a.update();
    a.update();
    assert!(!a.take_log().join("\n").contains("echo cue"));
    a.update();
    let log = a.take_log().join("\n");
    assert!(log.contains("script door.cs Condoor Cue 1 0") && log.contains("echo cue 1 0"), "{log}");
}

#[test]
fn unknown_objects_and_event_types_are_not_sent() {
    let mut a = active("sendEvent 0 nobody KQDoorEvent 1\nsendEvent 0 $1 KQFlyEvent\nsendEvent 0 $1\nsendEvent 0 Connor KQStatsChangeRequestEvent 0 0 0 0 25\n", &[]);
    a.click("Condoor", NEAR, 2350.0, None);
    assert_eq!(a.world.queue.len(), 1);
    a.update();
    let log = a.take_log().join("\n");
    assert!(log.contains("unknown object 'nobody'") && log.contains("'KQFlyEvent' unknown") && log.contains("usage: sendEvent"), "{log}");
    assert!(log.contains("KQStatsChangeRequestEvent 0 0 0 0 25 to Connor") && log.contains("Connor's stats unknown"), "{log}");
}

#[test]
fn the_open_door_box_stands_out_of_the_doorway() {
    let mut a = active(PLAIN, &[]);
    let closed = a.world.doors[0].collider().unwrap();
    a.click("Condoor", NEAR, 2350.0, None);
    for _ in 0..20 {
        a.update();
    }
    let open = a.world.doors[0].collider().unwrap();
    // The middle of the doorway (own (0, -125, 900) when closed) is
    // inside the closed box and outside the open one.
    let middle = closed.placement.to_world([0.0, -125.0, 900.0]);
    let inside = |c: &BoxCollider| distance_to_box(middle, &c.placement, c.min, c.max) == 0.0;
    assert!(inside(&closed) && !inside(&open));
    // The pick ray finds the door when closed.
    assert_eq!(
        Active::pick(&active(PLAIN, &[]), [0.0, -5000.0, 900.0], [0.0, 1.0, 0.0]).map(|(n, t)| (n, t.round())),
        Some(("Condoor".to_string(), 4810.0))
    );
}

/// A made-up trap script in the style of `clifTrap.cs` (not a copy):
/// on its first On it cues itself and switches itself off for Connor.
const TRAP: &str = "if test $2 == Init\n set T::Init 1\nelse if test $2 == On\n set T::Who $3\n sendEvent 0 $1 KQCueEvent 10 0\n KQObject::collision $1 -4\nelse if test $2 == Off\n set T::Out $3\nelse if test $2 == Cue\n echo cue $3\nendif\nendif\nendif\nendif\n";

fn with_trap(script: &'static str) -> Active {
    use crate::trap::TrapSettings;
    let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], [("trap.cs".to_string(), script.as_bytes().to_vec())]);
    a.add_traps([Trap::new(TrapSettings {
        name: "clifTrap".into(),
        position: [0.0; 3],
        rotation: crate::trap::IDENTITY_ROTATION,
        min: [-500.0, -500.0, 0.0],
        max: [500.0, 500.0, 1000.0],
        script: Some("trap.cs".into()),
        mask: 4,
        trap_type: 0,
        inner_percent: None,
        lookup_call: false,
        spirit_damage: None,
    })]);
    a.start();
    a
}

#[test]
fn a_watched_state_change_reaches_the_recipient_with_old_and_new() {
    // characters.md rules 14-17 (Q156): sdwtrap1.cs waits for $4 == 32.
    let mut a = with_trap("if test $2 == StateChange
 set L::seen $3 $4 $5
 if test $4 == 32
  set L::swapped 1
 endif
endif
");
    a.world.connor_state = Some(2);
    a.update();
    assert_eq!(a.scripts.vars.get("L::seen"), None, "not registered yet");
    a.world.state_change_notify(&["KQMonster::stateChangeNotify".into(), "clifTrap".into(), "Connor".into()], "t");
    a.world.connor_state = Some(32);
    a.update();
    assert_eq!(a.scripts.vars.get("L::seen"), Some("Connor 2 32"));
    assert_eq!(a.scripts.vars.get("L::swapped"), None);
    a.update();
    assert_eq!(a.scripts.vars.get("L::seen"), Some("Connor 2 32"), "no change, no message");
    a.world.connor_state = Some(2);
    a.update();
    assert_eq!(a.scripts.vars.get("L::seen"), Some("Connor 32 2"));
    assert_eq!(a.scripts.vars.get("L::swapped"), Some("1"));
    let log = a.take_log().join("
");
    assert!(log.contains("StateChange Connor 32 2 to clifTrap (sent by Connor's state change): its script ran"), "{log}");
}

#[test]
fn load_object_makes_a_still_object_that_can_be_deleted() {
    // anim-scripts.md rule 34 (Q157): sprgnbow.cs's corpse.
    let mut a = with_trap("");
    a.test_command("loadObject deadsprg sp_cadth.kqs 224700 183000 8345 0 0 -1.57", "t");
    let c = a.world.corpses.last().unwrap().clone();
    assert_eq!((c.name.as_str(), c.shape.as_str(), c.position, c.loaded), ("deadsprg", "sp_cadth.kqs", [224700.0, 183000.0, 8345.0], true));
    assert_eq!(c.rotation, kq8_data::objects::rotation([0.0, 0.0, -1.57]));
    assert_eq!(c.drawn_name(), "deadsprg");
    // Missing numbers are 0; `@` gives an automatic name.
    a.test_command("loadObject @ rok.kqs 5", "t");
    let c = a.world.corpses.last().unwrap();
    assert!(c.name.starts_with("NoName") && c.position == [5.0, 0.0, 0.0], "{c:?}");
    // Other files make nothing.
    let n = a.world.corpses.len();
    a.test_command("loadObject hut hut.dig", "t");
    a.test_command("loadObject x x.kq", "t");
    assert_eq!(a.world.corpses.len(), n);
    // apothgnm.cs deletes its `mortar` later.
    a.world.requests.clear();
    a.test_command("deleteObject deadsprg", "t");
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::Delete { name, .. } if name == "deadsprg")), "{:?}", a.world.requests);
}

#[test]
fn random_gives_whole_numbers_with_the_ends_half_as_often() {
    // anim-scripts.md rule 36 (Q158 b).
    let mut a = with_trap("");
    let mut counts = [0u32; 6];
    for _ in 0..12000 {
        let r: i64 = a.test_command("random 0 5", "t").unwrap().parse().unwrap();
        counts[r as usize] += 1;
    }
    assert!(counts[0] > 1000 && counts[0] < 1400 && counts[5] > 1000 && counts[5] < 1400, "{counts:?}");
    assert!(counts[1..5].iter().all(|&c| c > 2100 && c < 2700), "{counts:?}");
    for _ in 0..200 {
        let r: i64 = a.test_command("random 3.9 4.7", "t").unwrap().parse().unwrap();
        assert_eq!(r, 3 + (r - 3), "whole numbers");
        assert!((3..=4).contains(&r));
        let r: i64 = a.test_command("random", "t").unwrap().parse().unwrap();
        assert!((0..=100).contains(&r));
    }
}

#[test]
fn a_send_event_cue_with_at_goes_to_the_object_playing_it_now() {
    // anim-scripts.md rule 35 (Q158 a): raven.anm's cue at 0.0.
    let mut a = with_trap("if test $2 == Cue
 set T::cue $3 $4
endif
");
    let line = a.world.cue_event("clifTrap", "sendEvent @ KQCueEvent 10 0").unwrap();
    assert!(line.contains("queued for now"), "{line}");
    a.update();
    assert_eq!(a.scripts.vars.get("T::cue"), Some("10 0"));
    assert_eq!(a.world.cue_event("clifTrap", "playsound x.wav"), None);
    assert!(a.world.cue_event("clifTrap", "sendEvent nobody KQCueEvent 1").unwrap().contains("unknown object"));
}

fn connor_at(a: &mut Active, x: f32) -> Vec<String> {
    let balls = crate::collide::BallStack::from_box([-200.0, -200.0, 0.0], [200.0, 200.0, 1300.0]);
    let p = [x, 0.0, 0.0];
    let v = Visitor { name: "Connor", collision_type: CONNOR_TYPE, from: p, position: p, min: [-200.0, -200.0, 0.0], max: [200.0, 200.0, 1300.0], balls: &balls };
    a.connor_moved(&v)
}

#[test]
fn a_trap_loaded_while_playing_works_only_from_its_load_kq() {
    // objects.md rule 6, traps.md rules 1, 2: `ax.cs` loads
    // `henchtp.kq` when Connor takes the axe; its box counts from then.
    use crate::trap::TrapSettings;
    let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], [("trap.cs".to_string(), TRAP.as_bytes().to_vec())]);
    let settings = TrapSettings { name: "Henchtp".into(), position: [0.0; 3], rotation: crate::trap::IDENTITY_ROTATION, min: [-500.0, -500.0, 0.0], max: [500.0, 500.0, 500.0], script: Some("trap.cs".into()), mask: 4, trap_type: 0, inner_percent: None, lookup_call: false, spirit_damage: None };
    a.add_traps([Trap { gone: true, ..Trap::new(settings) }]);
    a.set_dormant([("henchtp.kq".to_string(), "Henchtp".to_string(), Some("trap.cs".to_string()))]);
    a.start();
    assert_eq!(a.scripts.vars.get("T::Init"), None, "no Init before its loadKQ");
    assert!(connor_at(&mut a, 0.0).is_empty(), "switched off: Connor walks through");
    connor_at(&mut a, 5000.0);
    assert_eq!(a.test_command("loadKQ henchtp.kq", "t").as_deref(), Some("0"));
    assert!(!a.world.traps[0].gone, "its box is in place");
    assert!(a.take_log().join("
").contains("its trap box is in place now"));
    assert_eq!(connor_at(&mut a, 0.0), vec!["Henchtp On Connor".to_string()]);
}

#[test]
fn an_attack_event_hurts_connor_by_the_shared_rule() {
    // connor-collision.md rules 16-17: Dead City's rivrtrap.cs sends 5000.
    let mut a = with_trap("");
    a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
    a.test_command("sendEvent 0 Connor KQAttackEvent rivrtrap 0 5000 1", "t");
    a.update();
    let c = a.world.connor_stats.unwrap();
    assert!(c.stats.0[0] < 0, "health {}", c.stats.0[0]);
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorDies { .. })), "{:?}", a.world.requests);
}

#[test]
fn direction_numbers_follow_the_surface_direction() {
    // connor-collision.md rule 9.
    assert_eq!(direction_number([0.0, 0.0, 1.0]), 1);
    assert_eq!(direction_number([0.9, 0.0, 0.1]), 1, "any upward part");
    assert_eq!(direction_number([0.0, 0.3, -0.2]), 6);
    assert_eq!(direction_number([1.0, 0.0, 0.0]), 2);
    assert_eq!(direction_number([0.3, -0.9, 0.0]), 3);
    assert_eq!(direction_number([-1.0, 0.2, 0.0]), 4);
    assert_eq!(direction_number([-0.1, 0.9, 0.0]), 5);
    // x = 0: not bumped to 4 / 6 ("Do not reproduce").
    assert_eq!(direction_number([0.0, -1.0, 0.0]), 3);
}

#[test]
fn connor_collision_runs_once_per_direction_until_0_2_s_without_touch() {
    // connor-collision.md rules 7-10 (D-10a): heart.cs tests $3 == 1.
    let mut a = with_trap("if test $2 == ConnorCollision\n set T::Dir $3\n set T::Calls $3\nendif\n");
    a.world.con_collision.insert("cliftrap".into());
    let up = [0.0, 0.0, 1.0];
    let calls = |a: &mut Active, normal: [f32; 3], mask: u32| {
        a.scripts.vars.set("T::Calls", "none".to_string());
        a.connor_touch("clifTrap", normal, mask);
        a.scripts.vars.get("T::Calls").unwrap_or("").to_string()
    };
    // The clocks start at 0: nothing in the first 0.2 s of game time.
    assert_eq!(calls(&mut a, up, 4), "none");
    for _ in 0..4 {
        a.update();
    }
    assert_eq!(calls(&mut a, up, 4), "1", "landing on top, 0.267 s after the touch at 0 s");
    a.update();
    assert_eq!(calls(&mut a, up, 4), "none", "still standing on it: no repeat");
    assert_eq!(calls(&mut a, [1.0, 0.0, 0.0], 4), "2", "another direction has its own clock");
    for _ in 0..4 {
        a.update();
    }
    assert_eq!(calls(&mut a, up, 4), "1", "again after more than 0.2 s without a touch");
    for _ in 0..4 {
        a.update();
    }
    assert_eq!(calls(&mut a, up, 0x1), "none", "its mask doesn't cover 4: not told");
    assert!(a.connor_touch("other", up, 4).is_none(), "no conCollisionAction");
}

#[test]
fn a_spirit_trap_drains_connor_only_while_a_spirit_passes() {
    // traps.md "Spirit traps" (D-9b): Dead City spirtp1-4, damage .2;
    // Cue 2 counts as "left" (the user's choice).
    use crate::trap::TrapSettings;
    let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], std::iter::empty::<(String, Vec<u8>)>());
    a.add_traps([Trap::new(TrapSettings {
        name: "spirtp1".into(),
        position: [0.0; 3],
        rotation: crate::trap::IDENTITY_ROTATION,
        min: [-250.0, -400.0, 0.0],
        max: [250.0, 400.0, 3000.0],
        script: None,
        mask: 4,
        trap_type: 0,
        inner_percent: None,
        lookup_call: false,
        spirit_damage: Some(0.2),
    })]);
    a.start();
    // Level 5 (maximum 50); protection 100, so the 1-point hit costs nothing (fighting.md rule 16).
    a.set_connor_stats(ConnorStats { stats: Stats([50, 10, 0, 100, 0]), level: 5 });
    let health = |a: &Active| a.world.connor_stats.unwrap().stats.0[0];
    let cue = |a: &mut Active, n: &str| {
        a.test_command(&format!("sendEvent 0 spirtp1 KQCueEvent {n} 0"), "t");
        a.update();
    };
    connor_at(&mut a, 0.0);
    assert_eq!(health(&a), 50, "no spirit: nothing");
    cue(&mut a, "1");
    assert_eq!(health(&a), 40, "a spirit comes while he is inside: 20 % of 50");
    cue(&mut a, "2");
    connor_at(&mut a, 2000.0);
    connor_at(&mut a, 0.0);
    assert_eq!(health(&a), 40, "Cue 2: the spirit has left");
    connor_at(&mut a, 2000.0);
    cue(&mut a, "1");
    a.set_connor_stats(ConnorStats { stats: Stats([3, 10, 0, 100, 0]), level: 5 });
    connor_at(&mut a, 0.0);
    assert_eq!(health(&a), 0, "entering while a spirit passes: below 1 %: whole part of (5 x 0.1) = 0 (Q188)");
    let log = a.world.fight_log.join("\n");
    assert!(log.contains("spirit trap spirtp1 (Connor came in while a spirit is passing): loss = whole part of (level 5 x 0.2 x 10) = 10; below 1 % of maximum 50: set to whole part of (level x 0.1) = 0: health 3 -> 0"), "{log}");
    assert!(!log.contains("first hit by a character"), "not by a character (Q188 c): {log}");
}

#[test]
fn a_thrown_rock_flies_its_arc_and_keeps_a_plate_down() {
    // ranged-weapons.md 8c-8d, traps.md 8a-8b (U-9b + Q202): Dead City's plates.
    use crate::trap::TrapSettings;
    let mut a = fighter();
    let (rock_types, _) = kq8_data::items::ItemTypes::parse(
        b"[InventoryItemTypeList]\nnumItems=1\nitem0=KQInventoryItemType\tINVITEM_Rock\t2050\t0\t0\t0\t0\t0\t1\tQuestItem\tIDBMP_X\t1 0 0 1\tNoModeChange\t0\t1\tnone\tnone\tnone\trok.kqs\tnone\t1\t256\n",
    );
    a.world.items = crate::item::Items::new(rock_types, [("rok.kqs".into(), [-30.0, -30.0, 0.0], [30.0, 30.0, 40.0])]);
    a.world.items.make("INVITEM_Rock", 2, Place::Carried("Connor".into())).unwrap();
    a.set_connor_stats(ConnorStats { stats: Stats([50, 10, 7, 0, 0]), level: 5 });
    a.add_traps([Trap::new(TrapSettings {
        name: "triptrp2".into(),
        position: [0.0, 2000.0, 0.0],
        rotation: crate::trap::IDENTITY_ROTATION,
        min: [-250.0, -250.0, 0.0],
        max: [250.0, 250.0, 475.0],
        script: None,
        mask: 519,
        trap_type: 0,
        inner_percent: None,
        lookup_call: false,
        spirit_damage: None,
    })]);
    let text = b"[Rock]\nclassType=KQProjectile\nshapeName=rok.kqs\nvelocity=2500\nmaxDistance=2500\nmeshName=rock\nscript=rockHit.cs\nparabola=1\npeakHeightOffset=500\nupVelocity=2500\n";
    let keys = kq8_data::characters::ProjectileKeys::from_section(&kq8_data::kq_text::parse(text)[0]).unwrap();
    assert!(keys.parabola && keys.peak_height_offset == 500.0 && keys.script.as_deref() == Some("rockHit.cs"));
    // Facing +y (heading pi), Connor's feet at the origin.
    a.world.launch_rock("prrock.kq", &keys, [0.0; 3], std::f32::consts::PI, [0.0, 2000.0, 0.0]);
    let b = &a.world.bolts[0];
    let r = b.rock.as_ref().unwrap();
    assert!((b.position[2] - 1349.0).abs() < 1.0, "starts 500 below the hand: {:?}", b.position);
    assert!((r.range - 1777.0).abs() < 1.0, "{}", r.range);
    assert!((r.at(r.range / 3.0)[2] - 1849.0).abs() < 1.0, "the top is the hand a third of the way");
    let mut n = 0;
    while !a.world.bolts.is_empty() && n < 40 {
        a.world.bolts_step(&FlatGround, &[], &[]);
        a.rocks_after_flight();
        n += 1;
    }
    let log = a.world.fight_log.join("\n");
    let trap_log = a.world.trap_log.join("\n");
    assert!(a.world.bolts.is_empty(), "{log}");
    assert!(log.contains("triptrp2 On") || log.contains("On rock"), "the plate's trap gets On: {log}");
    assert!(log.contains("reaches the floor grid"), "{log}");
    assert!(trap_log.contains("Cue 301 NoName"), "dropped rock enters before projectile leaves: {trap_log}");
    assert!(log.contains("Cue 302"), "projectile leaving drops count 2 -> 1 without Off: {log}");
    assert_eq!(a.world.traps[0].inside.len(), 1, "dropped rock keeps plate down: {log}");
    assert!(!log.contains(" Off "), "{log}");
}

#[test]
fn picking_up_thrown_rock_raises_plate_on_merge_and_non_merge_and_no_drop_sends_off() {
    // Q202 (traps.md rules 8a-8b, ranged-weapons.md 8d).
    use crate::trap::TrapSettings;
    let script = b"if test $2 == On\n  set plateOn $1\n  set countOn 1\n  return\nendif\nif test $2 == Cue\n  if test $3 == 301\n    set cue301 $4\n  endif\n  if test $3 == 302\n    set cue302 $4\n  endif\n  return\nendif\nif test $2 == Off\n  set plateOff $3\n  return\nendif\n";
    let (rock_types, _) = kq8_data::items::ItemTypes::parse(
        b"[InventoryItemTypeList]\nnumItems=1\nitem0=KQInventoryItemType\tINVITEM_Rock\t2050\t0\t0\t0\t0\t0\t1\tQuestItem\tIDBMP_X\t1 0 0 1\tNoModeChange\t0\t1\tnone\tnone\tnone\trok.kqs\tnone\t1\t256\n",
    );
    let text = b"[Rock]\nclassType=KQProjectile\nshapeName=rok.kqs\nvelocity=2500\nmaxDistance=2500\nmeshName=rock\nscript=rockHit.cs\nparabola=1\npeakHeightOffset=500\nupVelocity=2500\n";
    let keys = kq8_data::characters::ProjectileKeys::from_section(&kq8_data::kq_text::parse(text)[0]).unwrap();
    let make_world = |rock_count: i64| {
        let mut a = active("", &[]);
        a.world.sources.insert("triptrp1.cs".into(), script.to_vec());
        a.world.items = crate::item::Items::new(rock_types.clone(), [("rok.kqs".into(), [-30.0, -30.0, 0.0], [30.0, 30.0, 40.0])]);
        if rock_count > 0 {
            a.world.items.make("INVITEM_Rock", rock_count, Place::Carried("Connor".into())).unwrap();
        }
        a.add_traps([Trap::new(TrapSettings {
            name: "triptrp1".into(),
            position: [0.0, 2000.0, 0.0],
            rotation: crate::trap::IDENTITY_ROTATION,
            min: [-250.0, -250.0, 0.0],
            max: [250.0, 250.0, 475.0],
            script: Some("triptrp1.cs".into()),
            mask: 517,
            trap_type: 0,
            inner_percent: None,
            lookup_call: false,
            spirit_damage: None,
        })]);
        a
    };

    // Case 1: Connor carries 2 rocks -> stack merge on pickup -> Off.
    let mut a = make_world(2);
    a.world.launch_rock("prrock.kq", &keys, [0.0; 3], std::f32::consts::PI, [0.0, 2000.0, 0.0]);
    for _ in 0..40 {
        if a.world.bolts.is_empty() {
            break;
        }
        a.world.bolts_step(&FlatGround, &[], &[]);
        a.rocks_after_flight();
    }
    assert_eq!(a.scripts.vars.get("plateOn"), Some("triptrp1"));
    assert!(a.scripts.vars.get("cue301").is_some());
    assert!(a.scripts.vars.get("cue302").is_some());
    assert_eq!(a.scripts.vars.get("plateOff"), None);
    assert_eq!(a.world.traps[0].inside.len(), 1);
    let dropped = a.world.traps[0].inside[0].clone();
    let click = a.click(&dropped, [0.0, 1980.0, 0.0], 500.0, None);
    assert!(matches!(click, ClickResult::PickedUp(_)), "{click:?}");
    assert!(a.world.traps[0].inside.is_empty());
    assert_eq!(a.scripts.vars.get("plateOff"), Some(dropped.as_str()));

    // Case 2: Connor carries 1 rock -> drop leaves 0 in inventory -> non-merging pickup -> Off.
    let mut b = make_world(1);
    b.world.launch_rock("prrock.kq", &keys, [0.0; 3], std::f32::consts::PI, [0.0, 2000.0, 0.0]);
    for _ in 0..40 {
        if b.world.bolts.is_empty() {
            break;
        }
        b.world.bolts_step(&FlatGround, &[], &[]);
        b.rocks_after_flight();
    }
    assert_eq!(b.world.items.count("Connor", "INVITEM_Rock"), 0);
    assert_eq!(b.scripts.vars.get("plateOff"), None);
    let dropped_b = b.world.traps[0].inside[0].clone();
    let click_b = b.click(&dropped_b, [0.0, 1980.0, 0.0], 500.0, None);
    assert!(matches!(click_b, ClickResult::PickedUp(_)), "{click_b:?}");
    assert!(b.world.traps[0].inside.is_empty());
    assert_eq!(b.scripts.vars.get("plateOff"), Some(dropped_b.as_str()));

    // Case 3: Connor has 0 rocks when projectile lands -> nothing dropped -> projectile Die sends Off.
    let mut c = make_world(0);
    c.world.launch_rock("prrock.kq", &keys, [0.0; 3], std::f32::consts::PI, [0.0, 2000.0, 0.0]);
    for _ in 0..40 {
        if c.world.bolts.is_empty() {
            break;
        }
        c.world.bolts_step(&FlatGround, &[], &[]);
        c.rocks_after_flight();
    }
    assert!(c.world.traps[0].inside.is_empty());
    assert!(c.scripts.vars.get("plateOff").is_some());
}

#[test]
fn drop_item_takes_one_from_the_stack_and_lays_a_new_one() {
    // ranged-weapons.md 8f (U-9a): rockHit.cs's line.
    // (The test list's stacking type stands in for the rock.)
    let mut a = fighter();
    a.world.items = crate::item::tests::items();
    a.world.items.make("INVITEM_Crystal", 2, crate::item::Place::Carried("Connor".into())).unwrap();
    a.test_command("KQMonster::dropItem Connor INVITEM_Crystal 100 200 300", "t");
    assert_eq!(a.world.items.count("Connor", "INVITEM_Crystal"), 1);
    let laid: Vec<_> = a.world.items.objects.iter().filter(|o| o.kind == "INVITEM_Crystal" && o.in_world()).collect();
    assert_eq!(laid.len(), 1);
    assert_eq!((laid[0].quantity, laid[0].placement().map(|p| p.position)), (1, Some([100.0, 200.0, 300.0])));
    a.test_command("KQMonster::dropItem Connor INVITEM_Crystal 0 0 0", "t");
    a.test_command("KQMonster::dropItem Connor INVITEM_Crystal 0 0 0", "t");
    assert!(a.world.log.iter().any(|l| l.contains("Connor is not carrying INVITEM_Crystal")), "{:?}", a.world.log);
    assert_eq!(a.world.items.objects.iter().filter(|o| o.kind == "INVITEM_Crystal" && o.in_world()).count(), 2);
}

#[test]
fn an_attack_event_on_a_character_is_the_ordinary_hit() {
    // fighting.md rule 29a (Q190, U-5): lever1.cs's `KQAttackEvent $1 0 1 0`.
    let mut a = fighter();
    let name = a.world.anims[0].player.name.clone();
    let health = |a: &Active| a.world.anims[0].character.as_ref().unwrap().fight.as_ref().unwrap().stats.0[0];
    let before = health(&a);
    a.test_command(&format!("sendEvent 0 {name} KQAttackEvent lever1 0 1 0"), "t");
    a.update();
    let log = a.world.fight_log.join("\n");
    assert!(log.contains("the ordinary hit (fighting.md rule 29a)"), "{log}");
    assert!(health(&a) < before, "{log}");
    // Kind 4 (the rock) counts as Normal.
    a.test_command(&format!("sendEvent 0 {name} KQAttackEvent lever1 4 1 0"), "t");
    a.update();
    assert!(a.world.fight_log.join("\n").contains("kind Normal damage 1: the ordinary hit"), "{:?}", a.world.fight_log);
}

#[test]
fn the_spirit_drain_in_whole_numbers() {
    // traps.md "Spirit traps" (Q188): loss 2 x level; floor 0 up to level 10, 1 from 11 to 20.
    use crate::fight::spirit_numbers;
    assert_eq!(spirit_numbers(1, 0.2), (2, 0));
    assert_eq!(spirit_numbers(3, 0.2), (6, 0));
    assert_eq!(spirit_numbers(10, 0.2), (20, 0));
    assert_eq!(spirit_numbers(11, 0.2), (22, 1));
    assert_eq!(spirit_numbers(20, 0.2), (40, 1));
}

#[test]
fn a_trap_with_lookup_call_gets_lookup_after_init_through_the_queue() {
    // traps.md rule 15a (D-9a): Dead City trptrp12-15.
    use crate::trap::TrapSettings;
    let script = "if test $2 == Init\n set T::Init $1\nelse if test $2 == Lookup\n set T::Lookup $1\nendif\nendif\n";
    let settings = |name: &str, lookup_call: bool| TrapSettings {
        name: name.into(),
        position: [0.0; 3],
        rotation: crate::trap::IDENTITY_ROTATION,
        min: [-500.0, -500.0, 0.0],
        max: [500.0, 500.0, 1000.0],
        script: Some("trap.cs".into()),
        mask: 4,
        trap_type: 0,
        inner_percent: None,
        lookup_call,
        spirit_damage: None,
    };
    let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], [("trap.cs".to_string(), script.as_bytes().to_vec())]);
    a.add_traps([Trap::new(settings("trptrp12", true)), Trap::new(settings("plain", false))]);
    a.start();
    // Not yet: the notice waits in the queue for the first update.
    assert_eq!((a.scripts.vars.get("T::Init"), a.scripts.vars.get("T::Lookup")), (Some("plain"), None));
    a.update();
    assert_eq!(a.scripts.vars.get("T::Lookup"), Some("trptrp12"));
    let log = a.take_trap_log().join("\n");
    assert!(log.contains("trap trptrp12: lookup notice") && log.contains("lookupCall=1: Lookup"), "{log}");
    assert!(log.contains("trap plain: lookup notice") && log.contains("no lookupCall; nothing"), "{log}");
}

#[test]
fn a_trap_gets_init_on_and_off_with_its_name_and_connors() {
    let mut a = with_trap("if test $2 == Init\n set T::Init $1\nelse if test $2 == On\n set T::Who $3\nelse if test $2 == Off\n set T::Out $3\nendif\nendif\nendif\n");
    assert_eq!(a.scripts.vars.get("T::Init"), Some("clifTrap"));
    assert!(connor_at(&mut a, -2000.0).is_empty());
    assert_eq!(connor_at(&mut a, -600.0), ["clifTrap On Connor"]);
    assert_eq!(a.scripts.vars.get("T::Who"), Some("Connor"));
    assert!(connor_at(&mut a, 0.0).is_empty());
    assert_eq!(connor_at(&mut a, 800.0), ["clifTrap Off Connor"]);
    assert_eq!(a.scripts.vars.get("T::Out"), Some("Connor"));
    let log = a.take_trap_log().join("\n");
    assert!(log.contains("script trap.cs clifTrap Init") && log.contains("trap clifTrap: On Connor at (-600, 0, 0)"), "{log}");
    assert!(a.take_log().is_empty(), "trap lines stay out of doors.log");
}

#[test]
fn a_script_s_move_out_of_a_trap_gives_off_at_once() {
    let mut a = with_trap("if test $2 == On\n set T::Who $3\nelse if test $2 == Off\n set T::Out $3\nendif\nendif\n");
    assert_eq!(connor_at(&mut a, 0.0), ["clifTrap On Connor"]);
    let balls = crate::collide::BallStack::from_box([-200.0, -200.0, 0.0], [200.0, 200.0, 1300.0]);
    let far = [20_000.0, 0.0, 0.0];
    let v = Visitor { name: "Connor", collision_type: CONNOR_TYPE, from: far, position: far, min: [-200.0, -200.0, 0.0], max: [200.0, 200.0, 1300.0], balls: &balls };
    assert_eq!(a.connor_placed(&v), ["clifTrap Off Connor"]);
    assert_eq!(a.scripts.vars.get("T::Out"), Some("Connor"));
    // Put back inside by a script: not entered until he moves.
    let v = Visitor { from: [0.0; 3], position: [0.0; 3], ..v };
    assert!(a.connor_placed(&v).is_empty());
    assert!(a.take_trap_log().join("\n").contains("Off Connor (stay test right after a script's move, rule 5)"));
}

#[test]
fn a_trap_cues_itself_and_switches_itself_off_for_connor() {
    let mut a = with_trap(TRAP);
    assert_eq!(connor_at(&mut a, 0.0), ["clifTrap On Connor"]);
    assert_eq!(a.world.traps[0].settings.mask, 0, "bit 4 removed (rule 16)");
    // The cue (delay 0) is handled in the next update's events.
    a.update();
    let log = a.take_trap_log().join("\n");
    assert!(log.contains("KQCueEvent 10 0 to trap clifTrap") && log.contains("echo cue 10"), "{log}");
    assert!(log.contains("mask 0x4 -> 0x0; inside now: Connor"), "{log}");
    // Leaving: he was inside, so he still gets the Off (rule 16) ...
    assert_eq!(connor_at(&mut a, 5000.0), ["clifTrap Off Connor"]);
    assert_eq!(a.scripts.vars.get("T::Out"), Some("Connor"));
    // ... but can't come in again.
    assert!(connor_at(&mut a, 0.0).is_empty());
}

/// Made-up scripts in the style of `WorldInv.cs` and `Tavcoin.cs` (not
/// copies).
const MAKE: &str = "KQMonster::inventory world Crystal 3 1000 0 500 0 0 1.57\nKQObject::setScript $NewInvItem coin.cs\nset First $NewInvItem\nKQMonster::inventory\tworld\tcrystal\t1\t2000\t0\t-1\t0\t0\t0\ngive silverCoins 5\nset Gave $NewInvItem\n";
const COIN: &str = "if test $2 == ConnorAction\n KQMonster::speak Connor Connor 1000 15 14 108 1 0\n KQObject::setScript $1 none\n set Coin::Said $1\nendif\n";

fn with_items(script: &'static str) -> Active {
    let sources = [("s.cs".to_string(), script.as_bytes().to_vec()), ("coin.cs".to_string(), COIN.as_bytes().to_vec())];
    let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], sources);
    a.world.items = crate::item::tests::items();
    // Floor 700 below the surface everywhere (for z -1 / -2).
    a.world.heights = Some(Box::new(|_, _, floor| Some(if floor { 100.0 } else { 800.0 })));
    a.scripts.call("s.cs", &[], &mut a.world);
    a
}

#[test]
fn scripts_make_items_in_the_world_and_in_inventories() {
    let a = with_items(MAKE);
    let v = |k: &str| a.scripts.vars.get(k).map(str::to_string);
    assert_eq!((v("First"), v("Gave"), v("NewInvItem")), (Some("NoName0".into()), Some("NoName2".into()), Some("NoName2".into())));
    let it = &a.world.items;
    let c = it.get("noname0").unwrap();
    assert_eq!((c.quantity, c.place.clone(), c.script.as_deref()), (3, Place::World { position: [1000.0, 0.0, 500.0], angles: [0.0, 0.0, 1.57] }, Some("coin.cs")));
    // z -1 is the floor height there.
    assert_eq!(it.get("NoName1").unwrap().place, Place::World { position: [2000.0, 0.0, 100.0], angles: [0.0; 3] });
    assert_eq!(it.count("Connor", "INVITEM_SilverCoins"), 5);
    assert_eq!(a.scripts.vars.get(crate::script::RETURN), Some("0"));
    assert!(a.world.known.contains("noname0"), "new items are known objects");
    assert!(a.world.item_log.iter().any(|l| l.contains("made NoName0: INVITEM_Crystal x3 in the world at (1000, 0, 500)")), "{:?}", a.world.item_log);
}

#[test]
fn errors_make_nothing() {
    let a = with_items("KQMonster::inventory world ladybell 1 0 0 0\nset R1 $Console::Return\nKQMonster::inventory world Crystal 1\nset R2 $Console::Return\nKQMonster::inventory nobody Crystal\nset R3 $Console::Return\nKQMonster::inventory world Crystal 1 5 6\nset R4 $Console::Return\n");
    for r in ["R1", "R2", "R3", "R4"] {
        assert_eq!(a.scripts.vars.get(r), Some("1"), "{r}");
    }
    assert!(a.world.items.objects.is_empty());
    assert_eq!(a.scripts.vars.get("NewInvItem"), None);
}

#[test]
fn check_inventory_answers_1_for_found() {
    let a = with_items("give Crystal 2\nif KQMonster::checkInventory Connor crystal Found\n set A no\nelse\n set A yes\nendif\nKQMonster::checkInventory Connor SilverCoins\nset B $Console::Return\nKQMonster::checkInventory world Crystal\nset C $Console::Return\nKQMonster::checkInventory Connor NoSuchThing\nset D $Console::Return\n");
    let v = |k: &str| a.scripts.vars.get(k);
    // Rule 10: 1 = found, so an `if` on it takes the else branch.
    assert_eq!((v("A"), v("Found")), (Some("yes"), Some("NoName0")));
    assert_eq!((v("B"), v("C"), v("D")), (Some("0"), Some("0"), Some("0")));
}

#[test]
fn exist_gives_0_when_the_object_is_there() {
    // anim-scripts.md rule 38 (Q162): rooftrap.cs `if exist sprgnbow`.
    let script = "if exist Connor\n set A yes\nelse\n set A no\nendif\nexist nobody\nset B $Console::Return\nexist\nset C $Console::Return\nexist a b\nset D $Console::Return\ndeleteObject table\nexist TABLE\nset E $Console::Return\n";
    let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string(), "table".to_string()], [("s.cs".to_string(), script.as_bytes().to_vec())]);
    a.scripts.call("s.cs", &[], &mut a.world);
    let v = |a: &Active, k: &str| a.scripts.vars.get(k).map(str::to_string);
    assert_eq!(v(&a, "A").as_deref(), Some("yes"));
    assert_eq!(v(&a, "B").as_deref(), Some("1"));
    // Wrong word count: 0, which an `if` reads as yes.
    assert_eq!((v(&a, "C").as_deref(), v(&a, "D").as_deref()), (Some("0"), Some("0")));
    // Deleted: still there until the deleting event ends.
    assert_eq!(v(&a, "E").as_deref(), Some("0"));
    ScriptHost::event_done(&mut a.world);
    assert_eq!(a.test_command("exist table", "t").as_deref(), Some("1"));
    assert!(a.world.log.iter().any(|l| l.contains("exist TABLE: deleted in this same event: still there: 0")), "{:?}", a.world.log);
}

#[test]
fn ter_anim_switch_hands_the_animator_and_flag_over() {
    // emitters.md "terAnimSwitch": Dead City scale.cs, Daventry milltree.cs.
    let mut a = with_trap("");
    assert_eq!(a.test_command("terAnimSwitch Blood1", "t").as_deref(), Some("0"));
    assert_eq!(a.test_command("terAnimSwitch FullStream 0", "t").as_deref(), Some("0"));
    assert_eq!(a.test_command("terAnimSwitch", "t").as_deref(), Some("0"));
    let got: Vec<(String, Option<bool>)> = a
        .world
        .requests
        .iter()
        .filter_map(|r| match r {
            Request::TerAnimSwitch { name, flag, .. } => Some((name.clone(), *flag)),
            _ => None,
        })
        .collect();
    assert_eq!(got, vec![("Blood1".to_string(), None), ("FullStream".to_string(), Some(false))]);
    assert!(a.world.log.iter().any(|l| l.contains("usage: terAnimSwitch")), "{:?}", a.world.log);
}

#[test]
fn match_heights_hands_five_whole_numbers_over() {
    // terrain.md "matchHeights": Dead City scale.cs Cue 1.
    let mut a = with_trap("");
    assert_eq!(a.test_command("matchHeights 184000 170000 190500 178500 1", "t").as_deref(), Some("0"));
    assert_eq!(a.test_command("matchHeights 1 2 3", "t").as_deref(), Some("0"));
    let got: Vec<[i64; 5]> = a.world.requests.iter().filter_map(|r| match r {
        Request::MatchHeights { words, .. } => Some(*words),
        _ => None,
    }).collect();
    assert_eq!(got, vec![[184000, 170000, 190500, 178500, 1]]);
    assert!(a.world.log.iter().any(|l| l.contains("usage: matchHeights")), "{:?}", a.world.log);
}

#[test]
fn set_haze_hands_the_number_over_and_answers_0() {
    // object-lighting.md rule 33a (Q161): shadow.cs `setHaze 5000`.
    let mut a = with_trap("");
    assert_eq!(a.test_command("setHaze 5000", "t").as_deref(), Some("0"));
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::SetHaze { haze, .. } if *haze == 5000.0)), "{:?}", a.world.requests);
    assert!(a.world.log.iter().any(|l| l.contains("setHaze 5000: haze 5000, visible 7500")), "{:?}", a.world.log);
    // Wrong word count: the usage line, nothing changes, still 0.
    a.world.requests.clear();
    assert_eq!(a.test_command("setHaze", "t").as_deref(), Some("0"));
    assert_eq!(a.test_command("setHaze 1 2", "t").as_deref(), Some("0"));
    assert!(a.world.requests.is_empty());
}

#[test]
fn get_con_inventory_gives_each_place_s_id() {
    // inventory.md rules 20–26 (Q166): ID #s as in Invinfo.itl.
    let rows = [
        ("INVITEM_Fists", 1280, "ShortWeapon"),
        ("INVITEM_SmallAx", 1020, "ShortWeapon"),
        ("INVITEM_NoRanged", 1310, "LongWeapon"),
        ("INVITEM_NoArmor", 2120, "Armor"),
        ("INVITEM_FullArmor", 2080, "FullArmor"),
        ("INVITEM_LeatherGloves", 2000, "Gloves"),
    ];
    let mut text = format!("[InventoryItemTypeList]\nnumItems={}\n", rows.len());
    for (n, (name, id, cat)) in rows.iter().enumerate() {
        text.push_str(&format!("item{n}=\tKQInventoryItemType\t{name}\t{id}\t0\t0\t0\t0\t0\t0\t{cat}\tIDBMP_X\t1 0 0 1\tNoModeChange\t0\t1\tnone\tnone\tnone\tx.kqs\tnone\t1\t256\n"));
    }
    let script = "getConInventory\nset R $Console::Return\n";
    let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], [("s.cs".to_string(), script.as_bytes().to_vec())]);
    a.world.items = crate::item::Items::new(kq8_data::items::ItemTypes::parse(text.as_bytes()).0, []);
    let connor = || Place::Carried("Connor".into());
    for k in ["INVITEM_Fists", "INVITEM_NoRanged", "INVITEM_NoArmor"] {
        a.world.items.make(k, 1, connor()).unwrap();
    }
    // A glove lying in the world is not carried.
    a.world.items.make("INVITEM_LeatherGloves", 1, Place::World { position: [0.0; 3], angles: [0.0; 3] }).unwrap();
    a.scripts.call("s.cs", &[], &mut a.world);
    let v = |a: &Active, k: &str| a.scripts.vars.get(&format!("ConInv::{k}")).map(str::to_string);
    // Rule 23: the placeholders; the other six 0.
    let start: Vec<_> = ["Long", "Short", "Armor", "FullArmor", "UnderArmor", "Pants", "Gloves", "Helmet", "Boots"].iter().map(|k| v(&a, k)).collect();
    let want: Vec<_> = ["1310", "1280", "2120", "0", "0", "0", "0", "0", "0"].iter().map(|s| Some(s.to_string())).collect();
    assert_eq!(start, want);
    assert_eq!(a.scripts.vars.get("R"), Some("0"));
    assert!(a.world.item_log.iter().any(|l| l.ends_with("getConInventory: ConInv::Long:       1310")), "{:?}", a.world.item_log);
    // The small axe in place of the fists (rule 8 deletes the
    // placeholder): Short 1020. A full suit shows only in FullArmor.
    a.world.items.objects.retain(|o| o.kind != "INVITEM_Fists" && o.kind != "INVITEM_NoArmor");
    a.world.items.make("INVITEM_SmallAx", 1, connor()).unwrap();
    a.world.items.make("INVITEM_FullArmor", 1, connor()).unwrap();
    a.scripts.call("s.cs", &[], &mut a.world);
    assert_eq!((v(&a, "Short"), v(&a, "FullArmor"), v(&a, "Armor"), v(&a, "Gloves")), (Some("1020".into()), Some("2080".into()), Some("0".into()), Some("0".into())));
}

#[test]
fn clicking_an_item_in_reach_picks_it_up_and_runs_its_script_once() {
    let mut a = with_items(MAKE);
    // NoName0 at (1000, 0, 500), box x -60..70 turned 90 degrees.
    let near = [1000.0, -3000.0, 500.0];
    assert_eq!(a.click("NoName0", [1000.0, -9000.0, 500.0], 2350.0, None), ClickResult::TooFar);
    let bread = Item { object: "bread.1".into(), kind: "INVITEM_Bread".into() };
    assert_eq!(a.click("NoName0", near, 2350.0, Some(&bread)), ClickResult::Refused);
    assert!(a.world.items.get("NoName0").unwrap().in_world());
    // The pick ray finds it.
    assert_eq!(a.pick([1000.0, -5000.0, 600.0], [0.0, 1.0, 0.0]).map(|(n, _)| n), Some("NoName0".to_string()));
    assert_eq!(a.click("NoName0", near, 2350.0, None), ClickResult::PickedUp("NoName0".into()));
    let c = a.world.items.get("NoName0").unwrap();
    assert!(c.carried_by("Connor") && c.script.is_none(), "script removed by itself (setScript none)");
    assert_eq!(a.scripts.vars.get("Coin::Said"), Some("NoName0"));
    assert_eq!(a.world.items.count("Connor", "INVITEM_Crystal"), 3);
    let log = a.take_item_log().join("\n");
    assert!(log.contains("Connor's INVITEM_Crystal 0 -> 3; pickup sound energy.aud"), "{log}");
    assert!(a.world.sounds.iter().any(|s| s.name == "energy.aud" && s.placed.is_none()), "items.md rule 7: a plain sound");
    assert!(log.contains("script coin.cs NoName0 ConnorAction do do"), "{log}");
    // Gone from the world: not picked, a second click does nothing.
    assert_eq!(a.pick([1000.0, -5000.0, 600.0], [0.0, 1.0, 0.0]), None);
    assert_eq!(a.click("NoName0", near, 2350.0, None), ClickResult::Nothing);
}

#[test]
fn hidden_and_deleted_items_cant_be_clicked() {
    let mut a = with_items("KQMonster::inventory world Crystal 1 0 0 0\nKQObject::setHidden $NewInvItem 1\nKQMonster::inventory world Crystal 1 0 5000 0\ndeleteObject $NewInvItem\nKQObject::setDontLook NoName0 0\nKQObject::setHidden smlchst3 1\n");
    let it = &a.world.items;
    assert!(it.get("NoName0").unwrap().hidden && !it.get("NoName0").unwrap().do_not_point_at);
    assert_eq!(it.get("NoName1").unwrap().place, Place::Gone);
    assert_eq!(a.pick([0.0, -5000.0, 100.0], [0.0, 1.0, 0.0]), None);
    assert_eq!(a.click("NoName0", [0.0, -500.0, 0.0], 2350.0, None), ClickResult::Nothing);
    // setHidden on another placed object (3k-2): here it isn't loaded.
    assert!(a.take_log().join("\n").contains("setHidden: unknown object 'smlchst3'"));
}

/// A made-up chest script in the style of Swamp's `chest.cs` (not a
/// copy): it records every call.
const CHEST: &str = "set C::Last $2 $3\nif test $2 == EndLoop\n set C::EndLoop $3\nendif\nif test $2 == ConnorAction\n set C::Clicked 1\nendif\n";

fn with_chest(item: Option<&str>) -> Active {
    let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], [("chest.cs".to_string(), CHEST.as_bytes().to_vec())]);
    a.world.items = crate::item::tests::items();
    a.add_chests([ActiveChest {
        chest: crate::chest::tests::test_chest(item),
        script: Some("chest.cs".into()),
        // chest2.kqs's box (BOUNDS.KQ).
        bounds: Some(([-480.0, -310.0, 0.0], [470.0, 290.0, 2060.0])),
        collision_type: crate::chest::CHEST_TYPE,
        collision_mask: 0,
        hidden: false,
        do_not_point_at: false,
        gone: false,
    }]);
    a.start();
    a
}

/// Connor 1,000 in front of the chest.
const BY_CHEST: [f32; 3] = [0.0, -1310.0, 0.0];

fn chest_state(a: &Active) -> ChestState {
    a.world.chests[0].chest.state
}

#[test]
fn a_chest_opens_then_gives_its_item_then_is_empty() {
    let mut a = with_chest(Some("INVITEM_Crystal"));
    assert_eq!(a.scripts.vars.get("C::Last"), Some("Init"), "Init at the start");
    // 1st click: open plays, the item appears at invLoc.
    let r = a.click("smlchst3", BY_CHEST, 2350.0, None);
    assert_eq!(r, ClickResult::Chest { before: ChestState::Closed, after: ChestState::Open });
    let crystal = a.world.items.get("NoName0").unwrap().clone();
    assert_eq!((crystal.quantity, crystal.place), (3, Place::World { position: [0.0, 0.0, 301.0], angles: [0.0, 0.0, -2.5] }));
    assert_eq!(a.world.chests[0].chest.remembered.as_deref(), Some("NoName0"));
    assert_eq!(a.scripts.vars.get("C::Clicked"), None, "rule 6: the script is not run on a click");
    // The crystal lies inside the chest's box: the ray picks the chest.
    assert_eq!(a.pick([0.0, -5000.0, 400.0], [0.0, 1.0, 0.0]).map(|(n, _)| n), Some("smlchst3".to_string()));
    // `open` ends after 1 s (started in update 1, moves in 2..16); its
    // cue 3333 goes through the queue, handled in that same update
    // (Q119).
    for _ in 0..15 {
        a.update();
    }
    assert_eq!(a.scripts.vars.get("C::EndLoop"), None);
    a.update();
    assert_eq!(a.scripts.vars.get("C::EndLoop"), Some("open"));
    let log = a.take_log().join("\n");
    assert!(log.contains("cue 'playsound chstopen' fires (sound started)") && log.contains("script chest.cs smlchst3 EndLoop open"), "{log}");
    assert!(a.world.sounds.iter().any(|s| s.name == "chstopen" && s.placed.is_some_and(|p| p.min == 5_000.0 && p.max == 25_000.0)));
    // 2nd click: into Connor's inventory.
    let r = a.click("smlchst3", BY_CHEST, 2350.0, None);
    assert_eq!(r, ClickResult::Chest { before: ChestState::Open, after: ChestState::Empty });
    assert!(a.world.items.get("NoName0").unwrap().carried_by("Connor"));
    assert_eq!(a.world.items.count("Connor", "INVITEM_Crystal"), 3);
    assert_eq!(a.world.chests[0].chest.remembered, None);
    // 3rd click: the Empty remark, nothing else. Connor is not in Wait
    // or Move here (the test's default): he still turns to the chest
    // and the remark waits 0.5 s (Q103 e).
    a.world.requests.clear();
    assert!(!a.world.connor_can_turn);
    let r = a.click("smlchst3", BY_CHEST, 2350.0, None);
    assert_eq!(r, ClickResult::Chest { before: ChestState::Empty, after: ChestState::Empty });
    assert!(matches!(&a.world.requests[..], [Request::ConnorAuto { auto, .. }] if auto.target == [0.0, 0.0] && auto.cue.is_none()));
    let log = a.take_log().join("\n");
    assert!(log.contains("Empty remark 0 109 14 33 1…1: Connor (not Wait or Move) turns to face the chest"), "{log}");
    assert!(log.contains("waits 0.5 s"), "{log}");
    assert_eq!(a.world.items.objects.len(), 1, "no second item");
    // With doNotPointAt: no turn, at once.
    a.world.requests.clear();
    a.world.chests[0].do_not_point_at = true;
    a.world.talk.clear("Connor", a.world.now());
    a.click("smlchst3", BY_CHEST, 2350.0, None);
    assert!(a.world.requests.is_empty());
    assert!(a.take_log().join("\n").contains("doNotPointAt: no turn"));
}

#[test]
fn a_chest_without_an_item_goes_straight_to_empty() {
    let mut a = with_chest(None);
    a.click("smlchst3", BY_CHEST, 2350.0, None);
    assert_eq!(chest_state(&a), ChestState::Empty);
    assert!(a.world.items.objects.is_empty());
    assert_eq!(a.world.chests[0].chest.movement_name(), "open", "open still plays");
}

#[test]
fn an_item_already_picked_up_only_changes_the_state() {
    let mut a = with_chest(Some("Crystal"));
    a.click("smlchst3", BY_CHEST, 2350.0, None);
    // Picked up directly (possible when an item lies outside the box).
    assert_eq!(a.click("NoName0", BY_CHEST, 2350.0, None), ClickResult::PickedUp("NoName0".into()));
    a.click("smlchst3", BY_CHEST, 2350.0, None);
    assert_eq!((chest_state(&a), a.world.items.count("Connor", "INVITEM_Crystal")), (ChestState::Empty, 3));
    assert!(a.take_log().join("\n").contains("already in Connor's inventory: only the state changes"));
}

#[test]
fn far_away_with_an_item_in_hand_or_unclickable_nothing_happens() {
    let mut a = with_chest(Some("Crystal"));
    assert_eq!(a.click("smlchst3", [0.0, -6000.0, 0.0], 2350.0, None), ClickResult::TooFar);
    let bread = Item { object: "bread.1".into(), kind: "INVITEM_Bread".into() };
    assert_eq!(a.click("smlchst3", BY_CHEST, 2350.0, Some(&bread)), ClickResult::Refused);
    assert_eq!(chest_state(&a), ChestState::Closed);
    // `wizchest.cs`-style: hidden and not clickable until revealed.
    a.scripts.call("chest.cs", &[], &mut a.world);
    a.world.chests[0].collision_type = 1;
    assert_eq!(a.click("smlchst3", BY_CHEST, 2350.0, None), ClickResult::Nothing);
    assert_eq!(a.pick([0.0, -5000.0, 400.0], [0.0, 1.0, 0.0]), None);
    let reveal = "KQObject::setHidden smlchst3 0\nKQObject::collisionType smlchst3 32\n";
    let mut b = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], [("r.cs".to_string(), reveal.as_bytes().to_vec())]);
    b.add_chests(a.world.chests.drain(..));
    b.world.chests[0].hidden = true;
    b.scripts.call("r.cs", &[], &mut b.world);
    assert_eq!((b.world.chests[0].hidden, b.world.chests[0].collision_type), (false, 0x21));
    assert_eq!(b.click("smlchst3", BY_CHEST, 2350.0, None), ClickResult::Chest { before: ChestState::Closed, after: ChestState::Empty }, "no item types loaded here: holds nothing");
}

/// A building wall: the plane y = `y` of building `Pub`, entered by
/// every line crossing it, if `clickable`.
struct Wall {
    y: f32,
    clickable: bool,
}

impl ClickWalls for Wall {
    fn first_hit(&self, from: [f32; 3], to: [f32; 3]) -> Option<(String, f32)> {
        let (a, b) = (from[1] - self.y, to[1] - self.y);
        if !self.clickable || a * b > 0.0 || a == b {
            return None;
        }
        let len = (0..3).map(|k| (to[k] - from[k]).powi(2)).sum::<f32>().sqrt();
        Some(("Pub".into(), a / (a - b) * len))
    }
}

#[test]
fn a_clickable_wall_in_front_takes_the_click() {
    let a = with_chest(Some("Crystal"));
    // The chest's box starts at y -310; the camera looks along +y.
    let (from, dir) = ([0.0, -5000.0, 400.0], [0.0, 1.0, 0.0]);
    let chest = Some(("smlchst3".to_string(), 4690.0));
    assert_eq!(a.pick_line(from, dir, &Wall { y: -3000.0, clickable: true }), Pick::Building { name: "Pub".into(), t: 2000.0, behind: chest });
    // A wall behind the camera or behind the chest: the chest.
    assert_eq!(a.pick_line(from, dir, &Wall { y: -6000.0, clickable: true }), Pick::Seen { name: "smlchst3".into(), t: 4690.0 });
    assert_eq!(a.pick_line(from, dir, &Wall { y: 0.0, clickable: true }), Pick::Seen { name: "smlchst3".into(), t: 4690.0 });
    // A building that isn't clickable (colliderType 136) is not tested.
    assert_eq!(a.pick_line(from, dir, &Wall { y: -3000.0, clickable: false }), Pick::Seen { name: "smlchst3".into(), t: 4690.0 });
    // Looking away: only a wall can be hit.
    match a.pick_line(from, [0.0, -1.0, 0.0], &Wall { y: -6000.0, clickable: true }) {
        Pick::Building { name, t, behind: None } => assert!(name == "Pub" && (t - 1000.0).abs() < 0.01, "{t}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(a.pick_line(from, [0.0, -1.0, 0.0], &Wall { y: -3000.0, clickable: true }), Pick::Nothing);
}

fn building(script: Option<&str>, collision_type: u32) -> ActiveBuilding {
    ActiveBuilding {
        name: "Pub".into(),
        collision_type,
        script: script.map(String::from),
        accepts_inventory: None,
        accept_all_items: false,
        too_far_away_action: BUILDING_TOO_FAR_AWAY_ACTION,
        do_not_point_at: false,
        bounds: ([0.0, 0.0, 0.0], [1000.0, 1000.0, 1000.0]),
        placement: Placement::at([0.0; 3]),
    }
}

#[test]
fn reach_to_a_building_is_in_its_own_axes() {
    // The 1000-unit box turned 45 degrees about z: its corner (1000, 0)
    // goes to (707, 707), (0, 1000) to (-707, 707). The point (650, 50)
    // is inside the axis-aligned box around it, but about 424 outside
    // the turned box itself (rule 9).
    let mut a = with_building(None, 0x28);
    let c = std::f32::consts::FRAC_1_SQRT_2;
    a.world.buildings[0].placement = Placement { rotation: [[c, c, 0.0], [-c, c, 0.0], [0.0, 0.0, 1.0]], position: [0.0; 3] };
    let feet = [650.0, 50.0, 10.0];
    let own = a.world.buildings[0].placement.to_own(feet);
    assert!(own[1] < 0.0, "outside the turned box: {own:?}");
    // Reach 400: out; reach 450: in ("that doesn't work" with an item).
    let bread = Item { object: "bread.1".into(), kind: "INVITEM_Bread".into() };
    assert_eq!(a.click("Pub", feet, 200.0, Some(&bread)), ClickResult::Swallowed);
    assert_eq!(a.click("Pub", feet, 225.0, Some(&bread)), ClickResult::Refused);
    let log = a.take_log().join("
");
    assert!(log.contains("distance to its .dig box (its own axes) 424.3"), "{log}");
}

fn with_building(script: Option<&str>, collision_type: u32) -> Active {
    let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], [("b.cs".to_string(), b"set B::Got $2 $3\n".to_vec())]);
    a.add_buildings([building(script, collision_type)]);
    a
}

#[test]
fn a_building_without_a_script_swallows_the_click() {
    let mut a = with_building(None, 0x28);
    assert!(a.clickable_building(0));
    // In reach, and out of reach (tooFarAwayAction 1): swallowed.
    assert_eq!(a.click("Pub", [500.0, -100.0, 0.0], 2350.0, None), ClickResult::Swallowed);
    assert_eq!(a.click("Pub", [500.0, -9000.0, 0.0], 2350.0, None), ClickResult::Swallowed);
    // An item in hand, in reach: "that doesn't work" (rule 12).
    let bread = Item { object: "bread.1".into(), kind: "INVITEM_Bread".into() };
    assert_eq!(a.click("Pub", [500.0, -100.0, 0.0], 2350.0, Some(&bread)), ClickResult::Refused);
    let log = a.take_log().join("\n");
    assert!(log.contains("swallowed, no script"), "{log}");
    // With a script it gets the calls as a door (DeadCity's doorways).
    let mut a = with_building(Some("b.cs"), 0x28);
    let call = ["Pub", "ConnorAction", "TooFar", "TooFar"].map(String::from).to_vec();
    assert_eq!(a.click("Pub", [500.0, -9000.0, 0.0], 2350.0, None), ClickResult::Script(call));
    assert_eq!(a.scripts.vars.get("B::Got"), Some("ConnorAction TooFar"));
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::ClickTurn { .. })), "a building with a script turns Connor");
    // clicking.md rule 36 (Q105 c): its doNotPointAt is read.
    let mut a = with_building(Some("b.cs"), 0x28);
    a.world.buildings[0].do_not_point_at = true;
    a.click("Pub", [500.0, -9000.0, 0.0], 2350.0, None);
    assert!(!a.world.requests.iter().any(|r| matches!(r, Request::ClickTurn { .. })));
    assert!(a.take_log().join("\n").contains("doNotPointAt: no turn"));
    // colliderType 136: not clickable.
    let mut a = with_building(None, 0x88);
    assert!(!a.clickable_building(0));
    assert_eq!(a.click("Pub", [500.0, -100.0, 0.0], 2350.0, None), ClickResult::Nothing);
}

/// Made-up scripts in the style of `basket1.cs` and `smlchst1.cs` (not
/// copies).
const BASKET: &str = "if test $2 == ConnorAction\n if test $B::full == true\n  set B::full false\n  give crystal 5\n  sendEvent 0 $1 KQAnimPlayEvent open\n endif\nendif\nif test $2 == EndLoop\n set B::ended $3\nendif\nif test $2 == Init\n set B::init $1\nendif\n";
const SMALL_CHEST: &str = "if test $2 == ConnorAction\n if test $S::full == true\n  set S::full false\n  KQMonster::inventory world SilverCoins 35 300 0 0 0 0 1.57\n  KQObject::setScript $NewInvItem coin.cs\n  sendEvent 0 $1 KQAnimPlayEvent open\n else\n  KQMonster::speak Connor Connor 0 109 14 33 1 1\n endif\nendif\n";

fn with_object(script: &'static str, var: &str) -> Active {
    let sources = [("o.cs".to_string(), script.as_bytes().to_vec()), ("coin.cs".to_string(), COIN.as_bytes().to_vec())];
    let mut v = Vars::default();
    v.set(var, "true".into());
    let mut a = Active::new(v, vec![], vec![], ["Connor".to_string()], sources);
    a.world.items = crate::item::tests::items();
    let mut player = crate::named_anim::tests::still_then_open("basket1");
    player.movements[0].name = "stop".into();
    a.add_objects([ActiveObject {
        player,
        script: Some("o.cs".into()),
        bounds: Some(([-200.0, -200.0, 0.0], [200.0, 200.0, 400.0])),
        collision_type: 33,
        collision_mask: 0,
        accepts_inventory: None,
        accept_all_items: false,
        too_far_away_action: 0,
        do_not_point_at: false,
        hidden: false,
        gone: false,
        delete_when_done: false,
    }]);
    a.start();
    a
}

#[test]
fn a_kq_anim_once_reports_die_tells_its_listener_and_is_deleted() {
    // Made-up script: on a click, ask to be deleted when done, have
    // Connor listen, and play `open` (16 frames over 1 s).
    let script = "if test $2 == ConnorAction\n setDeleteWhenDone $1 1\n getEndLoop $1 Connor 1\n sendEvent 0 $1 KQAnimPlayEvent open\nendif\nif test $2 == Die\n set D::died $1 $3\nendif\n";
    let mut a = with_object(script, "x");
    // Not a KQAnimOnce yet: setDeleteWhenDone finds nothing (rule 13).
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    assert!(a.take_log().join("\n").contains("setDeleteWhenDone: could not find object 'basket1'"));
    a.world.objects[0].player.once = true;
    a.world.objects[0].player.start("stop");
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    assert!(a.world.objects[0].delete_when_done);
    let mut log = String::new();
    for _ in 0..20 {
        a.update();
        log.push_str(&a.take_log().join("\n"));
    }
    assert_eq!(a.scripts.vars.get("D::died"), Some("basket1 Normal"), "{log}");
    assert!(log.contains("tells Connor (getEndLoop: Cue 300 0 open)"), "{log}");
    assert!(!log.contains("EndLoop open"), "no EndLoop for a KQAnimOnce: {log}");
    assert!(a.world.is_deleted("basket1") && a.world.objects[0].gone, "{log}");
}

#[test]
fn a_kq_anim_once_among_the_other_animated_objects_reports_die_too() {
    // M5 5d-1 (the barrels' burst): rule 11 for `world.anims`.
    let script = "if test $2 == Init\n setDeleteWhenDone $1 1\n sendEvent 0 $1 KQAnimPlayEvent open\nendif\nif test $2 == Die\n set D::died $1 $3\nendif\n";
    let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], [("o.cs".to_string(), script.as_bytes().to_vec())]);
    let mut player = crate::named_anim::tests::still_then_open("burst");
    player.once = true;
    a.add_anims([AnimObject { player, script: Some("o.cs".into()), gone: false, character: None, translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
    a.call_named("burst", &["Init"]);
    let mut log = String::new();
    for _ in 0..25 {
        a.update();
        log.push_str(&a.take_log().join("\n"));
    }
    assert_eq!(a.scripts.vars.get("D::died"), Some("burst Normal"), "{log}");
    assert!(log.contains("(KQAnimOnce): deleted (setDeleteWhenDone"), "{log}");
    assert!(!log.contains("EndLoop open"), "no EndLoop for a KQAnimOnce: {log}");
}

#[test]
fn load_kq_while_playing_makes_new_copies_by_the_name_and_place_rules() {
    // M5 5d-2: objects.md rules 2, 6; anim-scripts.md rule 12.
    let script = "if test $2 == ConnorAction\n loadKQ burst.kq @ 100 200 300 0 0 1.57\n set T::n $ObjectName\n loadKQ burst.kq @ 400 200 300\n set T::m $ObjectName\n loadKQ wreck.kq same\n loadKQ wreck.kq same\n loadKQ wreck.kq other\nendif\n";
    let mut a = with_object(script, "x");
    let player = crate::named_anim::tests::still_then_open("barrelsm");
    let at = Placement::at([0.0; 3]);
    a.world.set_templates([
        ("BURST.KQ".to_string(), Template { name: "barrelsm".into(), script: None, placement: at, kind: TemplateKind::Anim { player: Box::new(player), click: None }, dithered: 2, class: "KQAnimOnce".into() }),
        ("wreck.kq".to_string(), Template { name: "barelded".into(), script: None, placement: Placement::at([7.0, 8.0, 9.0]), kind: TemplateKind::Still { bounds: Some(([-1.0; 3], [1.0; 3])), collision_type: 0x41, gravity: None }, dithered: 0, class: "KQObject".into() }),
    ]);
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    let log = a.take_log().join("\n");
    let (n, m) = (a.scripts.vars.get("T::n").map(str::to_string), a.scripts.vars.get("T::m").map(str::to_string));
    assert_eq!((n.as_deref(), m.as_deref()), (Some("NoName0"), Some("NoName1")), "@: the counter, at the line: {log}");
    let burst = a.world.anims.iter().find(|o| o.player.name == "NoName0").expect("in the world at once");
    assert_eq!(burst.player.base.position, [100.0, 200.0, 300.0]);
    assert!((burst.player.base.rotation[0][0] - 1.57f32.cos()).abs() < 1e-4, "the angles given");
    let second = a.world.anims.iter().find(|o| o.player.name == "NoName1").unwrap();
    assert_eq!(second.player.base.rotation, kq8_data::objects::rotation([0.0; 3]), "no angles: 0 0 0");
    let wreck = a.world.clickables.iter().find(|c| c.name == "barelded").expect("same: the file's name");
    assert_eq!(wreck.placement.position, [7.0, 8.0, 9.0], "no place: the file's");
    assert!(log.contains("ERROR loadKQ wreck.kq: a live object already has that name (barelded)"), "{log}");
    assert!(a.world.clickables.iter().any(|c| c.name == "other"));
    let spawns = a.world.requests.iter().filter(|r| matches!(r, Request::Spawn { .. })).count();
    assert_eq!(spawns, 4);
    // objects.md "Dithered objects" rule 8 (Q165): a copy applies its
    // file's `dithered=` when added; one with 0 has none.
    assert_eq!((a.world.dithered.get("noname0"), a.world.dithered.get("noname1")), (Some(&2), Some(&2)));
    assert!(!a.world.dithered.contains_key("barelded"));
}

#[test]
fn toss_items_throws_one_of_each_type_from_the_object_raised() {
    // M5 5d-5: items.md rule 12.
    let script = "if test $2 == ConnorAction\n KQObject::tossItems $1 100 Crystal,INVITEM_Crystal\n KQObject::tossItems nosuch 0 Crystal\nendif\n";
    let mut a = with_object(script, "x");
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    let log = a.world.item_log.join("\n");
    assert_eq!(a.world.flights.len(), 2, "{log}");
    assert!(a.world.flights.iter().all(|f| f.from == [0.0, 0.0, 100.0]), "raised by offsetZ: {log}");
    assert!(a.take_log().join("\n").contains("ERROR tossItems: no object 'nosuch'; nothing made"));
}

#[test]
fn pause_anim_toggles_and_set_anim_pos_sets_the_phase() {
    let script = "if test $2 == ConnorAction\n sendEvent 0 $1 KQAnimPlayEvent open\n pauseAnim $1\n pauseAnim nosuch\nendif\nif test $2 == Cue\n pauseAnim $1\n setAnimPos $1 0.5\nendif\n";
    let mut a = with_object(script, "x");
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    let log = a.take_log().join("\n");
    assert!(log.contains("pauseAnim: basket1, 0: paused (rule 14)"), "{log}");
    assert!(log.contains("pauseAnim:  could not find anim nosuch"), "{log}");
    for _ in 0..30 {
        a.update();
    }
    let p = &a.world.objects[0].player;
    assert_eq!((p.movement_name(), p.phase, p.paused), ("open", 0.0, true), "paused: the request started it but it doesn't move");
    a.world.queue.send(a.world.now(), 0.0, "basket1", "KQCueEvent", &["1".into()], "test");
    a.update();
    let log = a.take_log().join("\n");
    assert!(log.contains("resumed (rule 14)") && log.contains("setAnimPos: basket1, 0.5"), "{log}");
    a.update();
    assert!(a.world.objects[0].player.phase > 0.5);
}

#[test]
fn scripts_reach_the_other_animated_objects() {
    let script = "if test $2 == ConnorAction\n sendEvent 0 water KQAnimPlayEvent blocked\n pauseAnim water\n pauseAnim water\nendif\n";
    let mut a = with_object(script, "x");
    let mut player = crate::named_anim::tests::still_then_open("water");
    player.movements[1].name = "blocked".into();
    a.add_anims([AnimObject { player, script: None, gone: false, character: None, translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    a.update();
    let log = a.take_log().join("\n");
    assert!(log.contains("pauseAnim: water, 0: paused") && log.contains("pauseAnim: water, 0: resumed"), "{log}");
    assert!(log.contains("KQAnimPlayEvent blocked to object water"), "{log}");
    assert_eq!(a.world.anims[0].player.movement_name(), "blocked");
    let mut log = String::new();
    for _ in 0..20 {
        a.update();
        log.push_str(&a.take_log().join("\n"));
    }
    assert!(log.contains("cue 'playsound chstopen' fires") && log.contains("object water: movement 'blocked' finished"), "{log}");
    let mut d = with_object("deleteObject water\n", "x");
    d.add_anims([AnimObject { player: crate::named_anim::tests::still_then_open("water"), script: None, gone: false, character: None, translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
    d.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    assert!(d.world.anims[0].gone && d.world.is_deleted("water"));
}

#[test]
fn a_character_s_click_box_follows_it() {
    let mut a = with_object("x\n", "x");
    let mut player = crate::named_anim::tests::still_then_open("wiz");
    player.movements[0].name = "stop".into();
    let character = crate::character::Character::new(false, 0x20, 0.0, false, false, true, 1);
    a.add_anims([AnimObject { player, script: None, gone: false, character: Some(Box::new(character)), translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
    let at = Placement { rotation: crate::door::identity().m, position: [0.0; 3] };
    a.world.clickables.push(Clickable::plain("wiz", "KQMonster", [-100.0; 3], [100.0; 3], at, 33));
    a.world.characters_in_range.insert("wiz".into());
    assert_eq!(a.test_command("move wiz 0 5000 0 0 0 0 0", "t").as_deref(), Some("0"));
    a.update();
    let c = a.world.clickables.iter().find(|c| c.name == "wiz").unwrap();
    assert_eq!(c.placement.position, [5000.0, 0.0, 0.0]);
}

#[test]
fn the_swing_pick_meets_a_click_box_with_no_solid_box() {
    // ranged-weapons.md rule 32: clickables (0x21) are in the swing
    // pick; the bell a script brings in has a click box but no solid
    // box (the user's report: the swing met nothing). Away from the test's
    // own object at the origin.
    let mut a = with_object("x\n", "x");
    let at = Placement { rotation: crate::door::identity().m, position: [20000.0, 1000.0, 0.0] };
    a.world.clickables.push(Clickable::plain("bell", "KQAnimObject", [-100.0; 3], [100.0; 3], at, 0x8021));
    let hit = a.world.mask_pick([20000.0, 0.0, 0.0], [0.0, 1.0, 0.0], crate::weapons::SWING_PICK, &[], &[]);
    assert_eq!(hit.as_ref().map(|h| (h.name.as_str(), h.collision_type)), Some(("bell", 0x8021)));
    assert_eq!(hit.map(|h| h.point[1].round()), Some(900.0));
    assert_eq!(a.world.mask_pick([20000.0, 0.0, 0.0], [0.0, 1.0, 0.0], crate::weapons::AIM_PICK, &[], &[]), None, "no 0x40 or 0x08");
    assert_eq!(a.pick([20000.0, 0.0, 0.0], [0.0, 1.0, 0.0]).map(|(n, t)| (n, t.round())), Some(("bell".to_string(), 900.0)));
}

struct FlatGround;
impl crate::connor_mover::GroundLookup for FlatGround {
    fn ground(&self, _x: f32, _y: f32) -> Option<(f32, [f32; 3])> {
        Some((100.0, [0.0, 0.0, 1.0]))
    }
}

/// M5 5a-3: a goblin walking −Y at 917 for 25 updates from (0, 0,
/// 100) (it moves 24 × 917 / 15 = 1,467; not long enough for a stuck
/// escape); where does it end?
fn walk_into(setup: impl FnOnce(&mut Active, &mut Vec<crate::collide::BoxCollider>)) -> ([f32; 3], String) {
    let mut a = with_object("x\n", "x");
    let (mut c, mut p) = crate::character::tests::walker(917.0, 3068.0);
    p.name = "gob".into();
    c.collision_type = 0x42;
    c.bounds = Some(([-350.0, -800.0, 0.0], [350.0, 800.0, 1300.0]));
    a.add_anims([AnimObject { player: p, script: None, gone: false, character: Some(Box::new(c)), translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
    a.world.characters_in_range.insert("gob".into());
    a.world.characters_solid.insert("gob".into());
    let mut objects = Vec::new();
    setup(&mut a, &mut objects);
    assert_eq!(a.test_command("KQMonster::setState gob Move", "t").as_deref(), Some("0"));
    for _ in 0..25 {
        a.update();
        a.world.characters_gravity(&FlatGround, &[], &objects);
    }
    let log = a.world.character_log.join("\n");
    (a.world.anims[0].player.base.position, log)
}

#[test]
fn a_character_s_own_move_meets_objects_characters_and_connor() {
    // character-movement.md rule 33 (Q128): obstacles in its own move.
    let (free, _) = walk_into(|_, _| {});
    assert!((free[1] + 1467.0).abs() < 1.0, "nothing in the way: {free:?}");
    // A plain object (type 0x41) across its way at y −2000: it stops
    // with its ball a radius (800) short of the box, less 25.
    let (at, log) = walk_into(|_, o| {
        let mut b = crate::collide::BoxCollider { name: "cart".into(), min: [-3000.0, -100.0, 0.0], max: [3000.0, 100.0, 1000.0], placement: Placement { rotation: crate::door::identity().m, position: [0.0, -2000.0, 100.0] }, kind: Default::default() };
        b.kind.collision_type = 0x41;
        o.push(b);
    });
    assert!(at[1] > -1100.0 && at[1] < -1000.0, "{at:?}");
    assert!(log.contains("own move: across pass hit cart"), "{log}");
    // A trap (0x10): nothing.
    let (at, _) = walk_into(|_, o| {
        let mut b = crate::collide::BoxCollider { name: "trap".into(), min: [-3000.0, -100.0, 0.0], max: [3000.0, 100.0, 1000.0], placement: Placement { rotation: crate::door::identity().m, position: [0.0, -2000.0, 100.0] }, kind: Default::default() };
        b.kind.collision_type = 0x10;
        o.push(b);
    });
    assert!((at[1] + 1467.0).abs() < 1.0, "{at:?}");
    // Connor standing in its way (stand-in cylinder, radius 200): it
    // stops 800 + 200 from his position, less 25.
    let (at, log) = walk_into(|a, _| a.world.connor_at = Some([0.0, -2300.0, 100.0]));
    assert!(at[1] > -1300.0 && at[1] < -1250.0, "{at:?} {log}");
    assert!(log.contains("hit Connor"), "{log}");
    // Another goblin, standing (solid): 800 + 800.
    let (at, log) = walk_into(|a, _| {
        let mut player = crate::named_anim::tests::still_then_open("gob2");
        player.movements[0].name = "stop".into();
        player.base.position = [0.0, -2800.0, 100.0];
        let mut c = crate::character::Character::new(false, 0x20, 0.0, false, false, false, 2);
        c.bounds = Some(([-350.0, -800.0, 0.0], [350.0, 800.0, 1300.0]));
        a.add_anims([AnimObject { player, script: None, gone: false, character: Some(Box::new(c)), translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
        a.world.characters_solid.insert("gob2".into());
    });
    assert!(at[1] > -1200.0 && at[1] < -1150.0, "{at:?} {log}");
    assert!(log.contains("hit gob2"), "{log}");
    // colliderMask 0 (the Wizard, the Knight): through everything.
    let (at, _) = walk_into(|a, _| {
        a.world.connor_at = Some([0.0, -2300.0, 100.0]);
        a.world.anims[0].character.as_mut().unwrap().collision_mask = 0;
    });
    assert!((at[1] + 1467.0).abs() < 1.0, "{at:?}");
}

/// M5 5a-4: standing characters with their movement rules, in Wait.
fn watchers(names: &[(&str, Option<&str>, f32)]) -> Active {
    let mut a = with_object("x\n", "x");
    for (k, (name, team, alarm)) in names.iter().enumerate() {
        let mut player = crate::named_anim::tests::still_then_open(name);
        player.movements[0].name = "stop".into();
        player.base.position = [k as f32 * 1000.0, 0.0, 100.0];
        let mut c = crate::character::Character::new(false, 0x20, 0.0, false, false, false, k as u64);
        c.bounds = Some(([-350.0, -800.0, 0.0], [350.0, 800.0, 1300.0]));
        let kq = kq8_data::kq_text::parse(b"[Gob]\nclassType=KQMonster\nanimFile=g.anm\n");
        let mut s = kq8_data::characters::AiSettings::from_keys(&kq8_data::characters::CharacterKeys::from_section(&kq[0]).unwrap());
        s.team = team.map(str::to_string);
        s.alarm_radius = *alarm;
        c.ai = Some(crate::character_ai::Ai::new(s, player.base.position, 1300.0, false));
        a.add_anims([AnimObject { player, script: None, gone: false, character: Some(Box::new(c)), translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
        a.world.characters_in_range.insert(name.to_ascii_lowercase());
    }
    a.world.connor_at = Some([0.0, -5000.0, 100.0]);
    a
}

/// Updates until update `to`, with the movement rules.
fn watch(a: &mut Active, objects: &[crate::collide::BoxCollider], to: u64) {
    while a.world.updates < to {
        a.update();
        a.world.characters_ai(&FlatGround, &[], objects);
        a.world.characters_gravity(&FlatGround, &[], objects);
    }
}

#[test]
fn characters_see_connor_and_join_the_active_list() {
    // Rule 20: the sight test every 15th update, from the box top; in
    // Wait, seen → active (at most MaxMonsters).
    let mut a = watchers(&[("g1", None, 0.0), ("g2", None, 0.0), ("g3", Some("windguys"), 0.0)]);
    a.world.max_monsters = 2;
    watch(&mut a, &[], 14);
    assert!(!a.world.character_log.join("\n").contains("sight"), "the first test is at update 15");
    assert!(a.world.active_list.is_empty());
    watch(&mut a, &[], 16);
    let log = a.world.character_log.join("\n");
    assert!(log.contains("update 15: g1: sight (rule 20): can see Connor (a clear line; eye 1300"), "{log}");
    assert!(log.contains("g1: status:") && log.contains("Connor 5000 away"), "{log}");
    // g1 and g2 fill the two places; g3 (a team) takes g1's.
    assert_eq!(a.world.active_list, ["g2", "g3"], "{}", a.world.character_log.join("\n"));
    let log = a.world.character_log.join("\n");
    assert!(log.contains("g1: leaves the active list (rule 21): pushed off the active list by g3 (team windguys)"), "{log}");
    // Alarm radius 0: Connor is always farther than twice it: home.
    assert!(log.contains("put back on its home point (0, 0, 100) at once"), "{log}");
}

#[test]
fn a_plain_object_blocks_the_sight_line_a_character_does_not() {
    let mut a = watchers(&[("g1", None, 0.0)]);
    // A wall of a box between them (type 0x41).
    let mut wall = crate::collide::BoxCollider { name: "cart".into(), min: [-3000.0, -100.0, 0.0], max: [3000.0, 100.0, 3000.0], placement: Placement { rotation: crate::door::identity().m, position: [0.0, -2500.0, 100.0] }, kind: Default::default() };
    wall.kind.collision_type = 0x41;
    watch(&mut a, std::slice::from_ref(&wall), 20);
    let log = a.world.character_log.join("\n");
    assert!(log.contains("g1: sight (rule 20): can't see Connor (blocked by object cart"), "{log}");
    assert!(a.world.active_list.is_empty());
    // A character's type (0x42) is not in the line's mask: no block.
    wall.kind.collision_type = 0x42;
    watch(&mut a, std::slice::from_ref(&wall), 31);
    assert_eq!(a.world.active_list, ["g1"], "{}", a.world.character_log.join("\n"));
    // Going off takes it off the list; Connor near (alarm 3,000:
    // within 6,000): it stays where it is.
    a.world.anims[0].character.as_mut().unwrap().ai.as_mut().unwrap().settings.alarm_radius = 3000.0;
    a.world.anims[0].player.base.position = [0.0, -1000.0, 100.0];
    a.world.characters_in_range.clear();
    watch(&mut a, &[], 32);
    assert!(a.world.active_list.is_empty());
    assert_eq!(a.world.anims[0].player.base.position, [0.0, -1000.0, 100.0]);
    assert!(a.world.character_log.join("\n").contains("went off (neither near nor far); Connor 4000 away (2 × alarm radius 6000)"));
}

/// M5 5a-5: a goblin walker (917 / 3,068) at (0, 0, 100) with the
/// movement field `wander`, seeing Connor.
fn wanderer(wander: kq8_data::characters::Wander) -> Active {
    let mut a = with_object("x\n", "x");
    let (mut c, mut p) = crate::character::tests::walker(917.0, 3068.0);
    p.name = "gob".into();
    c.bounds = Some(([-350.0, -800.0, 0.0], [350.0, 800.0, 1300.0]));
    let kq = kq8_data::kq_text::parse(b"[Gob]\nclassType=KQMonster\nanimFile=g.anm\n");
    let mut s = kq8_data::characters::AiSettings::from_keys(&kq8_data::characters::CharacterKeys::from_section(&kq[0]).unwrap());
    s.wanders = wander.wanders();
    s.wander = wander;
    s.alarm_radius = 1000.0;
    c.ai = Some(crate::character_ai::Ai::new(s, p.base.position, 1300.0, false));
    a.add_anims([AnimObject { player: p, script: None, gone: false, character: Some(Box::new(c)), translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
    a.world.characters_in_range.insert("gob".into());
    a.world.connor_at = Some([20_000.0, 0.0, 100.0]);
    a
}

#[test]
fn an_active_wanderer_follows_its_points() {
    // Rules 9–11: active → Move; the first point (its own position) is
    // reached at once, it turns to the second and walks there, then
    // back to the first.
    use kq8_data::characters::Wander;
    let mut a = wanderer(Wander::Loop(vec![[0.0, 0.0, -1.0], [0.0, -5000.0, -1.0]]));
    watch(&mut a, &[], 14);
    assert_eq!(a.world.anims[0].character.as_ref().unwrap().state, crate::character::State::Wait, "not active before the first sight test");
    watch(&mut a, &[], 18);
    let log = a.world.character_log.join("\n");
    assert!(log.contains("wander points (rule 10): loop: (0, 0) (0, -5000)"), "{log}");
    assert!(log.contains("state Move (from Wait; wandering"), "{log}");
    assert!(log.contains("point 1 reached (0 < 250); heads for point 2 (0, -5000), 5000 away"), "{log}");
    // 5,000 − 250 at 917 a second: about 5.2 s.
    watch(&mut a, &[], 18 + 15 * 6);
    let log = a.world.character_log.join("\n");
    assert!(log.contains("point 2 reached") && log.contains("heads for point 1 (0, 0)"), "{log}");
    assert!(!log.contains("is stuck"), "{log}");
    // It turns round (3.5 rad/s) and walks back.
    watch(&mut a, &[], 18 + 15 * 8);
    let y = a.world.anims[0].player.base.position[1];
    assert!(y > -4600.0, "on its way back: {y}");
}

#[test]
fn an_active_character_fidgets_then_walks_on() {
    // Rules 15–18: the first fidget as soon as it is active, then Wait's
    // Stop and walking; the next due 2–12 s after the fidget ended; a
    // walking wanderer stops for it.
    use kq8_data::characters::Wander;
    let mut a = wanderer(Wander::Loop(vec![[0.0, 0.0, -1.0], [0.0, -50_000.0, -1.0]]));
    a.world.anims[0].player.movements.push(crate::named_anim::tests::movement("idle:react", 0.0, 1.0, false, false, vec![]));
    watch(&mut a, &[], 17);
    let log = a.world.character_log.join("\n");
    assert!(log.contains("idle time: fidget 'react' (1 of 1, at random) starts at once"), "{log}");
    assert!(!log.contains("state Move"), "no walking during the fidget: {log}");
    // The fidget lasts 1 s; then Stop, and walking on.
    watch(&mut a, &[], 40);
    let log = a.world.character_log.join("\n");
    let due_line = log.lines().find(|l| l.contains("fidget 'react' ended")).expect("ended");
    assert!(log.contains("'idle:react' ended in Wait: asks for Stop again"), "{log}");
    assert!(log.contains("state Move (from Wait; wandering"), "{log}");
    let secs: f64 = due_line.split("due in ").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap();
    assert!((2.0..=12.0).contains(&secs), "{due_line}");
    // When it is due again it stops walking and fidgets.
    watch(&mut a, &[], 40 + ((secs + 1.0) * 15.0) as u64);
    let log = a.world.character_log.join("\n");
    assert!(log.contains("idle time: stops walking for a fidget"), "{log}");
    assert_eq!(log.matches("idle time: fidget 'react'").count(), 2, "{log}");
}

#[test]
fn an_alarmed_character_chases_stops_at_reach_gives_up_and_goes_home() {
    // Rules 23–28 (the fight itself is the next study).
    use kq8_data::characters::Wander;
    let mut a = wanderer(Wander::None);
    {
        let ai = a.world.anims[0].character.as_mut().unwrap().ai.as_mut().unwrap();
        (ai.settings.alarm_radius, ai.settings.attack_dist, ai.settings.home_radius, ai.settings.chase_radius) = (4000.0, 1500.0, 3000.0, 6000.0);
    }
    a.world.connor_at = Some([0.0, -3500.0, 100.0]);
    watch(&mut a, &[], 16);
    let log = a.world.character_log.join("\n");
    assert!(log.contains("alarmed: sees Connor 3500 away, within its alarm radius 4000 (rule 23); reacts in"), "{log}");
    // Within 1 s it reacts: after him (walking or running).
    watch(&mut a, &[], 32);
    let log = a.world.character_log.join("\n");
    assert!(log.contains("state Move (from Wait; after Connor"), "{log}");
    // It stops within its attack distance, facing him.
    watch(&mut a, &[], 90);
    let log = a.world.character_log.join("\n");
    assert!(log.contains("within its attack distance 1500, and he has no forward / back key: stops, facing him") && log.contains("its attack is not due yet"), "{log}");
    let y = a.world.anims[0].player.base.position[1];
    assert!(y < -1900.0 && y > -2100.0, "1,500 short of him, give or take one update: {y}");
    // Connor runs far off (beyond twice the alarm radius): after the
    // chase timer it gives up and goes home, where it waits.
    a.world.connor_at = Some([0.0, -20_000.0, 100.0]);
    watch(&mut a, &[], 120);
    let log = a.world.character_log.join("\n");
    assert!(log.contains("gives up: Connor") && log.contains("beyond twice its alarm radius (rule 27); on its way home"), "{log}");
    watch(&mut a, &[], 300);
    let log = a.world.character_log.join("\n");
    assert!(log.contains("home reached (0, 0)"), "{log}");
    assert_eq!(a.world.anims[0].character.as_ref().unwrap().state, crate::character::State::Wait);
}

#[test]
fn a_zombie_rises_chases_and_sinks_back() {
    // character-movement.md rules 28, 30 (M5 5a-8).
    let mut a = with_object("x\n", "x");
    let (_, mut p) = crate::character::tests::walker(511.0, 511.0);
    p.name = "zom".into();
    p.movements.push(crate::named_anim::tests::movement("birth", 0.0, 1.0, false, false, vec![]));
    p.movements.push(crate::named_anim::tests::movement("hide", 0.0, 1.0, false, false, vec![]));
    let mut c = crate::character::Character::new(false, 0x10, 1.0, true, false, true, 3);
    c.in_range = true;
    c.unborn = true;
    c.bounds = Some(([-350.0, -350.0, 0.0], [350.0, 350.0, 1750.0]));
    c.mover = Some(Box::new(crate::connor_mover::Mover::character(p.base.position, true, [-350.0, -350.0, 0.0], [350.0, 350.0, 1750.0], (0x42, 0x281F), (325.0, 325.0), -1)));
    let kq = kq8_data::kq_text::parse(b"[Zombie]\nclassType=KQMonster\nanimFile=zombie.anm\nwanders=0\n");
    let mut s = kq8_data::characters::AiSettings::from_keys(&kq8_data::characters::CharacterKeys::from_section(&kq[0]).unwrap());
    (s.alarm_radius, s.attack_dist, s.home_radius, s.chase_radius) = (4000.0, 1100.0, 8000.0, 12000.0);
    let mut ai = crate::character_ai::Ai::new(s, p.base.position, 1750.0, true);
    ai.has_birth = true;
    c.ai = Some(ai);
    a.add_anims([AnimObject { player: p, script: None, gone: false, character: Some(Box::new(c)), translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
    a.world.characters_in_range.insert("zom".into());
    a.world.connor_at = Some([0.0, -3000.0, 100.0]);
    watch(&mut a, &[], 16);
    let log = a.world.character_log.join("\n");
    assert!(log.contains("alarmed: seen from underground within its alarm radius (rule 30)") && log.contains("rises in 1 s"), "{log}");
    assert!(a.world.anims[0].character.as_ref().unwrap().unborn, "still underground");
    watch(&mut a, &[], 32);
    let log = a.world.character_log.join("\n");
    assert!(log.contains("rises (rule 30): Connor 3000 away") && log.contains("'birth' starts at once"), "{log}");
    let c = a.world.anims[0].character.as_ref().unwrap();
    assert!(!c.unborn && c.state != crate::character::State::Birth);
    // After 'birth' it comes after him.
    watch(&mut a, &[], 60);
    assert!(a.world.character_log.join("\n").contains("state Move (from Wait; after Connor"));
    // Connor far away: it gives up, sinks back ('hide'), underground again.
    a.world.connor_at = Some([0.0, -50_000.0, 100.0]);
    watch(&mut a, &[], 140);
    let log = a.world.character_log.join("\n");
    assert!(log.contains("its list has hide: Birth, 'hide'") && log.contains("'hide' ended in Birth: underground again"), "{log}");
    assert!(a.world.anims[0].character.as_ref().unwrap().unborn);
    // When `hide` ended it left the list and is back on its home point.
    assert!(log.contains("underground (rule 30): its 'hide' ended; off the active list") && log.contains("on its home point (0, 0, 100)"), "{log}");
    assert!(a.world.active_list.is_empty());
    assert_eq!(a.world.anims[0].player.base.position, [0.0, 0.0, 100.0]);
    // Connor comes back within its alarm radius: it rises again by the
    // rising test (rule 30), from home.
    a.world.connor_at = Some([0.0, -3000.0, 100.0]);
    watch(&mut a, &[], 200);
    let log = a.world.character_log.join("\n");
    assert_eq!(log.matches("alarmed: seen from underground").count(), 2, "{log}");
    assert_eq!(log.matches("rises (rule 30)").count(), 2, "{log}");
    assert!(!a.world.anims[0].character.as_ref().unwrap().unborn);

    // A script can also send a risen zombie back to Unborn. It must
    // cease blocking Connor in the same update, before a later AI step.
    a.world.characters_solid.insert("zom".into());
    a.world.update_character_colliders();
    assert_eq!(a.world.character_colliders.len(), 1);
    let actor = &mut a.world.anims[0];
    let line = actor.character.as_deref_mut().unwrap().set_state(
        &mut actor.player, "Unborn", &[], a.world.updates as f64 / 15.0,
    );
    assert!(line.contains("underground"), "{line}");
    a.world.update_character_colliders();
    assert!(a.world.character_colliders.is_empty());
}

#[test]
fn within_reach_it_follows_a_connor_who_holds_a_move_key() {
    // Rule 25 (Q133 b, the user's check): it stops only while he has no
    // forward / back key.
    use kq8_data::characters::Wander;
    let mut a = wanderer(Wander::None);
    {
        let ai = a.world.anims[0].character.as_mut().unwrap().ai.as_mut().unwrap();
        (ai.settings.alarm_radius, ai.settings.attack_dist, ai.settings.home_radius, ai.settings.chase_radius) = (4000.0, 1500.0, 3000.0, 6000.0);
    }
    a.world.connor_at = Some([0.0, -3500.0, 100.0]);
    a.world.connor_move_key = true;
    // (He doesn't really move here: held long enough, it would walk
    // into him, be stuck and run off, rule 7.)
    watch(&mut a, &[], 70);
    let log = a.world.character_log.join("
");
    assert!(log.contains("within reach but moving (forward / back key): it follows him at reach"), "{log}");
    assert!(!log.contains("stops, facing him"), "{log}");
    // He lets go of the key: it stops.
    a.world.connor_move_key = false;
    watch(&mut a, &[], 73);
    let log = a.world.character_log.join("\n");
    assert!(log.contains("he has no forward / back key: stops, facing him"), "{log}");
}

/// goblin22 for the fight (M5 5c): the wanderer with `attack` (1 s,
/// cut short until 0.1875, `Do` at 0.5), alarm 4,000, reach 1,500,
/// stats 15 / 2 / 2 / 0 / 3, attack delay 1 s.
fn fighter() -> Active {
    use crate::door::Cue;
    let mut a = wanderer(kq8_data::characters::Wander::None);
    let cue = |phase: f32, action: &str| Cue { phase, action: action.into() };
    let o = &mut a.world.anims[0];
    o.player.movements.push(crate::named_anim::tests::movement("attack", 0.0, 1.0, false, false, vec![cue(0.0, "interruptable 1"), cue(0.1875, "interruptable 0"), cue(0.5, "do")]));
    let c = o.character.as_mut().unwrap();
    c.fight = Some(crate::fight::Fight::new(crate::fight::tests::settings([15, 2, 2, 0, 3], 1.0)));
    let ai = c.ai.as_mut().unwrap();
    (ai.settings.alarm_radius, ai.settings.attack_dist, ai.settings.home_radius, ai.settings.chase_radius) = (4000.0, 1500.0, 3000.0, 6000.0);
    a
}

#[test]
fn the_tower_skeleton_greets_connor_once_on_a_rope_and_hears_a_ranged_weapon() {
    // fighting.md 7a (T-4a).
    let mut a = fighter();
    let name = a.world.anims[0].player.name.clone();
    a.world.anims[0].character.as_mut().unwrap().tower = Some(crate::tower_skeleton::TowerSkeleton::new(Some(5000.0), None, None, 0.0));
    let tell = |a: &mut Active, old: &str, new: &str| {
        let now = a.world.now();
        a.world.queue.send(now, 0.0, &name, "StateChange", &["Connor".into(), old.into(), new.into()], "test");
        a.update();
    };
    tell(&mut a, "2", "4096");
    assert!(!a.world.fight_log.join("\n").contains("the greeting"));
    tell(&mut a, "4096", "2");
    let log = a.world.fight_log.join("\n");
    assert!(log.contains("Connor gets off a rope the first time: the greeting"), "{log}");
    assert!(a.world.log.iter().any(|l| l.contains("speak") && l.contains("2000 16 0 18")), "{:?}", a.world.log);
    // Its line is not said in this test world: the greeting ends at
    // once; with no camera place known, the controls come back here.
    a.update();
    assert!(a.world.fight_log.join("\n").contains("no flight back (so no Cue 201), controls on (ours)"), "{:?}", a.world.fight_log);
    for _ in 0..4 {
        a.update();
    }
    assert!(a.world.fight_log.join("\n").contains("greeting (fighting.md 7a): the music mtower.aud"), "0.2 s later: {:?}", a.world.fight_log);
    tell(&mut a, "4096", "2");
    assert_eq!(a.world.fight_log.iter().filter(|l| l.contains("the greeting")).count(), 1, "only once");
    // A swap ending with a ranged weapon ready; one ending with none: nothing.
    a.world.weapon_mode = crate::weapons::WeaponMode::Ranged;
    tell(&mut a, "32", "2");
    a.world.weapon_mode = crate::weapons::WeaponMode::None;
    tell(&mut a, "32", "2");
    assert_eq!(a.world.fight_log.iter().filter(|l| l.contains("readies a ranged weapon")).count(), 1);
}

#[test]
fn the_greeting_flies_the_camera_back_and_cue_201_from_connor_wakes_the_tower_skeleton() {
    // fighting.md 7a (Q195, U-2).
    let mut a = fighter();
    let name = a.world.anims[0].player.name.clone();
    a.world.anims[0].character.as_mut().unwrap().tower = Some(crate::tower_skeleton::TowerSkeleton::new(Some(5000.0), None, None, 0.0));
    a.world.anims[0].character.as_mut().unwrap().ai.as_mut().unwrap().settings.alarm_radius = 0.0;
    a.world.state_change_notify(&["KQMonster::stateChangeNotify".into(), name.clone(), "Connor".into()], "t");
    let cue201 = |a: &mut Active| {
        a.world.camera_flight_ended();
        a.update();
        a.update();
    };
    // Before the greeting: passed on, but nothing.
    cue201(&mut a);
    let log = a.world.fight_log.join("\n");
    assert!(log.contains("before its greeting: nothing"), "{log}");
    assert!(a.world.log.iter().any(|l| l.contains("passed on to his state-change list") && l.contains(&name)), "{:?}", a.world.log);
    // The greeting with the camera's place known: the cut, then the flight back.
    a.world.camera_at = Some([100.0, -6000.0, 2000.0]);
    let now = a.world.now();
    a.world.queue.send(now, 0.0, &name, "StateChange", &["Connor".into(), "4096".into(), "2".into()], "test");
    a.update();
    assert!(a.world.log.iter().any(|l| l.contains("move KQCamera 0 ")), "the cut: {:?}", a.world.log);
    a.update();
    assert!(a.world.log.iter().any(|l| l.contains("KQCamera::addCamLoc 100 -6000 2000 1")), "{:?}", a.world.log);
    assert!(a.world.log.iter().any(|l| l.contains("KQCamera::flyToCamLoc")), "{:?}", a.world.log);
    // The flight's end: its real alarm radius.
    cue201(&mut a);
    let log = a.world.fight_log.join("\n");
    assert!(log.contains("after its greeting: the camera follows Connor, controls on") && log.contains("-> 5000 (realAlarm)"), "{log}");
    assert_eq!(a.world.anims[0].character.as_ref().unwrap().ai.as_ref().unwrap().settings.alarm_radius, 5000.0);
    let mut loaded = fighter();
    let c = loaded.world.anims[0].character.as_deref_mut().unwrap();
    c.tower = Some(crate::tower_skeleton::TowerSkeleton::new(Some(5000.0), None, None, 0.0));
    c.ai.as_mut().unwrap().settings.alarm_radius = 0.0;
    loaded.world.restore_alarm_spoken(&a.world.alarm_spoken);
    let c = loaded.world.anims[0].character.as_ref().unwrap();
    assert!(c.tower.as_ref().unwrap().greeted);
    assert_eq!(c.ai.as_ref().unwrap().settings.alarm_radius, 5000.0);
}

#[test]
fn tower_cue50_second_cuts_to_connor_follows_and_pops_music_after_death() {
    // fighting.md 7a (Q197): Cue 50 #2 cuts in front of Connor (-Y),
    // follows him, finishes death, and queues KQMusic::pop 0.2 s later.
    use crate::character::state_number::*;
    assert_eq!((TILE2, TILE3, SCALES, FALL), (16_384, 65_536, 131_072, 262_144));

    let mut a = fighter();
    let name = a.world.anims[0].player.name.clone();
    a.world.anims[0].character.as_mut().unwrap().tower = Some(crate::tower_skeleton::TowerSkeleton::new(Some(5000.0), None, None, 0.0));
    a.world.anims[0].character.as_mut().unwrap().tower.as_mut().unwrap().fall = Some(crate::tower_skeleton::FallStage::Waiting);
    a.world.connor_at = Some([1000.0, 2000.0, 500.0]);
    a.world.connor_heading = 0.0; // faces -Y

    // Cue 50 #1: scream part 2 only.
    let now = a.world.now();
    a.world.queue.send(now, 0.0, &name, "KQCueEvent", &["50".into(), "0".into()], "test");
    a.update();
    assert!(a.world.music.is_empty());

    // Cue 50 #2: cut to (1000, -3000, 1500), follow Connor, death finishes.
    a.world.requests.clear();
    let now = a.world.now();
    a.world.queue.send(now, 0.0, &name, "KQCueEvent", &["50".into(), "0".into()], "test");
    a.update();
    assert!(a.world.anims[0].gone, "death_ended marks skeleton gone on Cue 50 #2");
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::Move { who, position, .. } if who == "KQCamera" && (position[0] - 1000.0).abs() < 1.0 && (position[1] + 3000.0).abs() < 1.0 && (position[2] - 1500.0).abs() < 1.0)), "{:?}", a.world.requests);
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::CameraFollow { connor: true, .. })));
    assert!(a.world.music.is_empty(), "KQMusic::pop waits 0.2 s");

    // +0.2 s in game time (3 updates at 15 Hz) -> MusicRequest::Pop("mtower.aud")
    // even though the skeleton is marked gone.
    for _ in 0..2 {
        a.update();
    }
    assert!(a.world.music.is_empty(), "not before 0.2 s");
    a.update();
    assert_eq!(a.world.music, [MusicRequest::Pop(crate::tower_skeleton::MUSIC.into())], "{:?}", a.world.music);
}

#[test]
fn a_character_attacks_at_once_then_every_swing_plus_its_delay() {
    // fighting.md rules 6–10 and the Do instead of rule 11b (M5 5c-3).
    let mut a = fighter();
    a.world.connor_at = Some([0.0, -3500.0, 100.0]);
    watch(&mut a, &[], 200);
    let log = a.world.fight_log.join("
");
    let starts: Vec<u64> = a.world.fight_log.iter().filter(|l| l.contains(": attack (rule 7,")).map(|l| l["update ".len()..].split(':').next().unwrap().parse().unwrap()).collect();
    assert!(log.contains("attack (rule 7, moving)") && log.contains("attack time 0.00 -> never"), "the first comes at once, from Move: {log}");
    assert!(log.contains("attack (rule 7, standing)"), "then standing (no key held): {log}");
    assert!(log.contains("Do (Attack at phase 0.5"), "{log}");
    assert!(log.contains("'Attack' ended: next attack due at") && log.contains("now + attackDelay 1 s"), "{log}");
    assert!(starts.len() >= 3, "{log}");
    // Between two swings: its length (1 s) + the delay (1 s), give or
    // take the update it starts in.
    for w in starts.windows(2).skip(1) {
        assert!((29..=32).contains(&(w[1] - w[0])), "{starts:?}
{log}");
    }
    // Rule 11b's Do instead: no stop while the swing from Move plays.
    let first = a.world.character_log.iter().position(|l| l.contains("attack (rule 7, moving)")).unwrap();
    let ended = a.world.character_log.iter().position(|l| l.contains("'Attack' ended")).unwrap();
    assert!(!a.world.character_log[first..ended].iter().any(|l| l.contains("stops, facing him")), "{log}");
}

#[test]
fn its_swings_hurt_connor_until_he_dies() {
    // fighting.md rules 13, 16, 18, 29 (M5 5c-4): a zombie's 15.
    let mut a = fighter();
    a.world.anims[0].character.as_mut().unwrap().fight.as_mut().unwrap().stats.0[1] = 15;
    a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
    a.world.connor_at = Some([0.0, -3500.0, 100.0]);
    watch(&mut a, &[], 600);
    let log = a.world.fight_log.join("
");
    assert!(log.contains("Do (Attack at phase 0.5333): hits Connor: distance") && log.contains("hand damage 15, Normal"), "{log}");
    assert!(log.contains("Connor: hit by gob, Normal: D 15, R "), "{log}");
    assert!(log.contains("first empty-handed hit by gob: help: built-in tip #140"), "{log}");
    assert_ne!(a.world.help.tip_bits & crate::help::TIP_EMPTY_HAND_HIT, 0);
    assert!(log.contains("is below 0: his dying state, kind Normal"), "{log}");
    assert!(a.world.connor_stats.unwrap().stats.0[0] < 0);
    assert!(a.world.connor_dying);
    // While dying, hits are ignored (the requests are taken by the
    // viewer, so here they pile up: one ConnorDies only).
    assert_eq!(a.world.requests.iter().filter(|r| matches!(r, Request::ConnorDies { .. })).count(), 1);
    assert!(log.contains("ignored, he is dying (rule 29)"), "{log}");
}

#[test]
fn a_swing_misses_when_connor_is_behind_it() {
    // Rule 13: the front half. Connor stands right behind it, within
    // reach; it can't turn (noTurn), so its swings miss.
    let mut a = fighter();
    a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
    a.world.anims[0].character.as_mut().unwrap().no_turn = true;
    a.world.connor_at = Some([0.0, 1000.0, 100.0]);
    watch(&mut a, &[], 120);
    let log = a.world.fight_log.join("
");
    assert!(log.contains("gob missing Connor, too far away: miss, not in its front half: distance 1000, reach 1500"), "{log}");
    assert!(!log.contains("hits Connor"), "{log}");
    assert_eq!(a.world.connor_stats.unwrap().stats.0[0], 10);
}

#[test]
fn connor_s_do_hits_his_target_misses_or_hits_dead_air() {
    // fighting.md rules 39-41, 16 (M5 5c-5).
    let mut a = fighter();
    a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
    a.world.connor_fight = Some(crate::fight::ConnorFight { ouch_sound: "conrow3.aud".into(), min_damage_factor: 0.75, max_damage_factor: 4.0, fp_list: None, short_lists: vec![], short_fp_lists: vec![], long_lists: vec![], long_fp_lists: vec![], shoot_offsets: vec![], start_projectile: None, start_offset: [0.0; 3] });
    // The goblin at (0, 0, 100); Connor 2,000 south of it, facing it
    // (heading pi faces +y).
    let from = [0.0, -2000.0, 100.0];
    a.world.connor_do(from, std::f32::consts::PI, 2350.0, Some("gob"), false, "attack");
    let log = a.world.fight_log.join("\n");
    assert!(log.contains("hits gob: distance 2000, reach 2350") && log.contains("hand damage 10 = 10, Normal"), "{log}");
    assert!(log.contains("gob: hit by Connor, Normal: D 10, R "), "{log}");
    let h = a.world.anims[0].character.as_ref().unwrap().fight.as_ref().unwrap().stats.0[0];
    assert!((3..=7).contains(&h), "15 - (8 to 12): {h}");
    // Facing away: a miss; no target: dead air.
    a.world.connor_do(from, 0.0, 2350.0, Some("gob"), false, "attack");
    a.world.connor_do(from, std::f32::consts::PI, 2350.0, None, false, "attack");
    let log = a.world.fight_log.join("\n");
    assert!(log.contains("Connor missing gob, too far away: miss, not in its front half"), "{log}");
    assert!(log.contains("no target: he hits dead air"), "{log}");
    // The big swing: x 0.75 to 4, cut.
    a.world.connor_do(from, std::f32::consts::PI, 2350.0, Some("gob"), true, "attack2");
    assert!(a.world.fight_log.join("\n").contains("(the big swing, 0.75 to 4, cut)"));
}

#[test]
fn first_non_chicken_kill_in_daventry_queues_madness_remark_once() {
    let mut dc = fighter();
    dc.world.world_name = "DeadCity".into();
    dc.world.death_ended(0, 1.0);
    assert!(!dc.world.first_kill_remark);
    assert!(!dc.world.talk.is_talking(CONNOR));

    let mut ck = fighter();
    ck.world.world_name = "Daventry".into();
    ck.world.anims[0].character.as_mut().unwrap().fight.as_mut().unwrap().settings.type_name = "chicken".into();
    ck.world.death_ended(0, 1.0);
    assert!(!ck.world.first_kill_remark);
    assert!(!ck.world.talk.is_talking(CONNOR));

    let mut dv = fighter();
    dv.world.world_name = "Daventry".into();
    dv.world.death_ended(0, 1.0);
    assert!(dv.world.first_kill_remark);
    assert!(dv.world.talk.is_talking(CONNOR));
    assert!(dv.world.fight_log.join("\n").contains("first kill in Daventry") && dv.world.talk.log.join("\n").contains("1000 0 0 62 1"));

    let j = crate::journey::Journey::take(&dv.world, &dv.scripts.vars, "Daventry");
    assert!(j.first_kill_remark);
    let mut dv2 = fighter();
    dv2.world.world_name = "Daventry".into();
    j.give(&mut dv2.world, &mut dv2.scripts.vars);
    assert!(dv2.world.first_kill_remark);
    dv2.world.death_ended(0, 2.0);
    assert!(!dv2.world.talk.is_talking(CONNOR));
}

/// The goblin with a `react` (0.6 s, one-shot) added, health 500 so it
/// never dies, Connor 1,400 south of it standing.
fn hit_goblin() -> Active {
    let mut a = fighter();
    let o = &mut a.world.anims[0];
    let mut react = crate::named_anim::tests::movement("react", 0.0, 1.0, false, false, vec![]);
    react.play_time = 0.6;
    o.player.movements.push(react);
    o.character.as_mut().unwrap().fight.as_mut().unwrap().stats.0[0] = 500;
    a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
    a.world.connor_at = Some([0.0, -1400.0, 100.0]);
    a
}

#[test]
fn attack_timer_changes_only_if_a_hit_interrupts_wait_or_move() {
    use crate::character::State;
    for state in [State::Wait, State::Move] {
        for react in [false, true] {
            let mut a = hit_goblin();
            watch(&mut a, &[], 40);
            let actor = &mut a.world.anims[0];
            actor.player.cut_short = true;
            let c = actor.character.as_deref_mut().unwrap();
            c.state = state;
            let f = c.fight.as_mut().unwrap();
            f.attack_time = crate::fight::NEVER;
            f.settings.normal_react_percent = Some(if react { 0.0 } else { 2.0 });
            a.world.hit_character(0, "Connor", 10, crate::fight::HitKind::Normal);
            let f = a.world.anims[0].character.as_ref().unwrap().fight.as_ref().unwrap();
            assert_eq!(f.flinching.is_some(), react, "{state:?}");
            assert_eq!(f.attack_time.is_finite(), react, "{state:?}");
        }
    }
}

#[test]
fn a_hit_character_flinches_or_says_ouch_and_runs_after_connor() {
    // fighting.md rules 22-24, 26 (M5 5c-6).
    let mut a = hit_goblin();
    watch(&mut a, &[], 40);
    let from = [0.0, -1400.0, 100.0];
    let mut flinches = 0;
    let mut ouches = 0;
    for k in 0..40 {
        watch(&mut a, &[], 40 + k * 5);
        let last = a.world.fight_log.len();
        a.world.connor_do(from, std::f32::consts::PI, 2350.0, Some("gob"), false, "attack");
        let new = a.world.fight_log[last..].join("\n");
        flinches += new.matches("flinches: 'React'").count();
        ouches += new.matches("ouch sound sword.aud").count();
    }
    let log = a.world.fight_log.join("\n");
    assert!(flinches > 0 && ouches > 0, "{log}");
    assert!(log.contains("chase timer 5 s, hit count 1 (rule 22)"), "{log}");
    assert!(log.contains("the alarm with run (rule 26): gob (hit count 2, chase timer 10 s"), "{log}");
    assert!(log.contains("its last flinch ended") || log.contains("can't be cut short"), "a flinch refused at some point: {log}");
    assert!(log.contains("its flinch 'React' ended: no flinch for 2 s"), "{log}");
    // Never two flinches starting within 2 s of a flinch's end: with
    // hits every 5 updates (1/3 s) and a 0.6 s flinch, at most one in
    // about every 2.6 s.
    let starts: Vec<u64> = a.world.fight_log.iter().filter(|l| l.contains("flinches: 'React'")).map(|l| l["update ".len()..].split(':').next().unwrap().parse().unwrap()).collect();
    for w in starts.windows(2) {
        assert!(w[1] - w[0] >= 39, "{starts:?}");
    }
    assert!(a.world.anims[0].character.as_ref().unwrap().ai.as_ref().unwrap().hit_count >= 2, "the alarm with run: hit count 2 at least");
}

#[test]
fn hit_unseen_with_no_team_it_runs_with_no_target() {
    // fighting.md rule 28 (M5 5c-6): it could not see him.
    let mut a = hit_goblin();
    a.world.connor_at = Some([0.0, -3000.0, 100.0]);
    {
        let ai = a.world.anims[0].character.as_mut().unwrap().ai.as_mut().unwrap();
        ai.settings.alarm_radius = 1500.0;
    }
    watch(&mut a, &[], 20);
    assert!(a.world.anims[0].character.as_ref().unwrap().ai.as_ref().unwrap().active, "active by its first sight test");
    a.world.anims[0].character.as_mut().unwrap().ai.as_mut().unwrap().sees = false;
    a.world.hit_character(0, "Connor", 10, crate::fight::HitKind::Normal);
    let log = a.world.fight_log.join("\n");
    assert!(log.contains("hit while not alarmed, no team: runs with no target, fighting.md rule 28"), "{log}");
    assert!(a.world.anims[0].character.as_ref().unwrap().ai.as_ref().unwrap().hunting);
    // It heads for the point 0.52 rad anticlockwise off the line to
    // him; within its alarm radius it is alarmed with no delay.
    watch(&mut a, &[], 120);
    let log = a.world.fight_log.join("\n");
    assert!(log.contains("alarmed while hunting: no reaction delay (fighting.md rule 28)"), "{}", a.world.character_log.join("
"));
}

#[test]
fn a_character_dies_then_gives_experience_a_corpse_and_goes() {
    // fighting.md rules 30, 32, 33 (M5 5c-7).
    let mut a = fighter();
    let o = &mut a.world.anims[0];
    o.player.movements.push(crate::named_anim::tests::movement("die", 0.0, 1.0, false, false, vec![]));
    let f = o.character.as_mut().unwrap().fight.as_mut().unwrap();
    f.settings.dead_dts = Some("g2dead.kqs".into());
    a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
    a.world.connor_at = Some([0.0, -1400.0, 100.0]);
    watch(&mut a, &[], 40);
    a.world.hit_character(0, "Connor", 100, crate::fight::HitKind::Normal);
    let c = a.world.anims[0].character.as_ref().unwrap();
    assert_eq!((c.state, c.collision_type, c.collision_mask, c.gravity), (crate::character::State::Die, 0, 0, false));
    assert_eq!(c.fight.as_ref().unwrap().stats.0[0], 0);
    assert!(!a.world.active_list.iter().any(|n| n == "gob"));
    // It never changes state again; hits only take health.
    assert!(a.test_command("KQMonster::setState gob Wait", "t").is_some());
    assert_eq!(a.world.anims[0].character.as_ref().unwrap().state, crate::character::State::Die);
    a.world.hit_character(0, "Connor", 10, crate::fight::HitKind::Normal);
    assert!(a.world.fight_log.join("\n").contains("it is dying: nothing else (rule 21)"));
    assert_eq!(a.test_command("exist gob", "t").as_deref(), Some("0"), "dying: still there");
    // Experience only when the death movement ends (1 s).
    assert_eq!(a.world.connor_stats.unwrap().stats.0[4], 0);
    watch(&mut a, &[], 60);
    let log = a.world.fight_log.join("\n");
    assert!(log.contains("its death ended (rule 32): Connor gets its experience 3"), "{log}");
    assert_eq!(a.world.connor_stats.unwrap().stats.0[4], 3);
    assert_eq!(a.world.corpses.len(), 1);
    assert_eq!((a.world.corpses[0].shape.as_str(), a.world.corpses[0].position), ("g2dead.kqs", a.world.anims[0].player.base.position));
    assert!(a.world.anims[0].gone);
    assert!(log.contains("first kill (type goblin2)"), "{log}");
    assert!(log.contains("no script: Die Normal not called"), "{log}");
    // anim-scripts.md rule 38 (Q162): removed after its Die; the
    // corpse has no name of its own.
    assert_eq!(a.test_command("exist gob", "t").as_deref(), Some("1"));
}

/// fighting.md rules 31, 31a (C-2): a goblin dropping a crossbow
/// (named like a part of its die movement) and coins; dies, runs to
/// the death's end. Returns it and the part's place in the last frame.
fn weapon_dropper() -> (Active, kq8_data::shape::Transform) {
    use kq8_data::shape::Transform;
    let mut a = fighter();
    let rows = [("INVITEM_SmCrossbow", "LongWeapon", "scbow.kqs"), ("INVITEM_SilverCoins", "Money", "coin.kqs")];
    let mut text = format!("[InventoryItemTypeList]\nnumItems={}\n", rows.len());
    for (n, (name, cat, shape)) in rows.iter().enumerate() {
        text.push_str(&format!("item{n}=\tKQInventoryItemType\t{name}\t{n}\t0\t0\t0\t0\t0\t0\t{cat}\tIDBMP_X\t1 0 0 1\tNoModeChange\t0\t1\tnone\tnone\tnone\t{shape}\tnone\t1\t256\n"));
    }
    a.world.items = crate::item::Items::new(kq8_data::items::ItemTypes::parse(text.as_bytes()).0, []);
    // `scbow.kqs`'s body (kq8 shape-parts): half a turn about z.
    a.world.items.set_bodies([("SCBOW.kqs".to_string(), Transform { flags: 0, m: [[-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]], p: [-2.0, 214.1, 0.0] })]);
    // The die movement: the crossbow part falls from the hand to the
    // ground, a quarter turn about z in the last frame.
    let start = Transform { flags: 0, m: crate::door::identity().m, p: [-565.0, -20.0, 478.0] };
    let last = Transform { flags: 0, m: [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]], p: [-550.0, -415.0, -48.0] };
    let mut die = crate::named_anim::tests::movement("die", 0.0, 1.0, false, false, vec![]);
    die.frame_parts = (0..16).map(|k| vec![("body".to_string(), start), ("SmCrossbow".to_string(), if k == 15 { last } else { start })]).collect();
    let o = &mut a.world.anims[0];
    o.player.movements.push(die);
    let f = o.character.as_mut().unwrap().fight.as_mut().unwrap();
    f.settings.drops = vec![kq8_data::characters::ItemEntry { name: "INVITEM_SmCrossbow".into(), quantity: 1 }, kq8_data::characters::ItemEntry { name: "INVITEM_SilverCoins".into(), quantity: 3 }];
    a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
    a.world.connor_at = Some([0.0, -1400.0, 100.0]);
    watch(&mut a, &[], 40);
    a.world.hit_character(0, "Connor", 100, crate::fight::HitKind::Normal);
    // Rule 31: the coins fly at once; the crossbow is not made yet.
    let log = a.world.item_log.join("\n");
    assert!(log.contains("INVITEM_SmCrossbow x1: names a part of 'Die' frame 0: kept for the die movement's end, not thrown (rule 31a)"), "{log}");
    assert_eq!(a.world.flights.len(), 1, "{log}");
    assert_eq!(a.world.items.objects.iter().map(|o| o.kind.as_str()).collect::<Vec<_>>(), ["INVITEM_SilverCoins"]);
    // A movement waiting starts when the death ends (as `Stop` does
    // in Dead City): the weapon still goes on the die movement's last
    // frame.
    a.world.anims[0].player.waiting = Some("attack".into());
    watch(&mut a, &[], 60);
    assert_eq!(a.world.anims[0].player.movement_name(), "attack");
    let base = a.world.anims[0].player.base;
    let owner = Transform { flags: 0, m: base.rotation, p: base.position };
    (a, crate::door::chain(&owner, &last))
}

#[test]
fn a_dying_characters_weapon_is_laid_where_the_death_leaves_it() {
    let (mut a, part) = weapon_dropper();
    // Rule 31a.1: made at the end, its body on the part.
    let bow = a.world.items.objects.iter().find(|o| o.kind == "INVITEM_SmCrossbow").cloned().expect("made at the end");
    let at = bow.placement().unwrap();
    let body_at = at.to_world([-2.0, 214.1, 0.0]);
    assert!((0..3).all(|k| (body_at[k] - part.p[k]).abs() < 0.5), "{body_at:?} vs {:?}", part.p);
    // Its x axis: the body's (−x) turned by the part's quarter turn.
    let x = at.direction_to_world([-1.0, 0.0, 0.0]);
    let want = std::array::from_fn::<f32, 3, _>(|k| part.m[0][k]);
    assert!((0..3).all(|k| (x[k] - want[k]).abs() < 1e-4), "{x:?} vs {want:?}");
    assert_eq!(a.world.flights.iter().filter(|f| f.item == bow.name).count(), 0, "not thrown");
    assert_eq!(a.scripts.vars.get("NewInvItem"), Some(bow.name.as_str()));
    // Rule 31a.2, 31a.3: the line is free: it stays exactly there.
    assert_eq!(a.world.laid_checks.len(), 1);
    a.world.laid_checks_step(&FlatGround, &[], &[]);
    let log = a.world.item_log.join("\n");
    assert!(log.contains("it stays there, no throw, no fall (rule 31a.3)"), "{log}");
    assert_eq!(a.world.items.get(&bow.name).unwrap().placement(), Some(at));
    assert!(a.world.laid_checks.is_empty() && a.world.flights.iter().all(|f| f.item != bow.name));
}

#[test]
fn a_laid_weapon_behind_a_wall_is_thrown_instead() {
    let (mut a, _) = weapon_dropper();
    let feet = a.world.anims[0].player.placement().position;
    let bow = a.world.items.objects.iter().find(|o| o.kind == "INVITEM_SmCrossbow").unwrap().name.clone();
    let lying = a.world.items.get(&bow).unwrap().placement().unwrap().position;
    // A wall halfway between the item and the feet, 1,000 up.
    let mid: [f32; 3] = std::array::from_fn(|k| (lying[k] + feet[k]) / 2.0);
    let mut kind = crate::collide::ColliderKind::default();
    kind.collision_type = 1;
    let wall = crate::collide::BoxCollider { name: "wall".into(), min: [-30.0, -30.0, 0.0], max: [30.0, 30.0, 3000.0], placement: Placement { rotation: crate::door::identity().m, position: [mid[0], mid[1], feet[2]] }, kind };
    a.world.laid_checks_step(&FlatGround, &[], &[wall]);
    let log = a.world.item_log.join("\n");
    assert!(log.contains("line test blocked by object wall: thrown instead (rule 31a.2)"), "{log}");
    assert_eq!(a.world.flights.iter().filter(|f| f.item == bow).map(|f| f.from).collect::<Vec<_>>(), [feet], "thrown from the feet");
}

#[test]
fn inv_in_connors_special_list_lays_a_real_item_on_the_named_part() {
    // anim-scripts.md rule 16 (Q167; C-3): the roof kill's
    // `Inv,SmCrossBow`: no throw, no line test, no NewInvItem.
    use kq8_data::shape::Transform;
    let (mut a, _) = weapon_dropper();
    let (flights, checks) = (a.world.flights.len(), a.world.laid_checks.len());
    a.scripts.vars.set("NewInvItem", "before".into());
    let owner = Transform { flags: 0, m: kq8_data::objects::rotation([0.0, 0.0, -1.57]), p: [224700.0, 183000.0, 8160.0] };
    let part = Transform { flags: 0, m: [[-0.939, 0.270, -0.215], [-0.329, -0.888, 0.321], [-0.104, 0.372, 0.922]], p: [1990.1, 2108.3, 66.1] };
    let on = crate::door::chain(&owner, &part);
    let line = a.world.lay_inv_item("SmCrossBow", Some(on), &owner, "'hdthree' frame 54");
    assert!(line.contains("its body part on part 'SmCrossBow' of 'hdthree' frame 54"), "{line}");
    let bow = a.world.items.objects.last().unwrap().clone();
    assert_eq!((bow.kind.as_str(), bow.quantity), ("INVITEM_SmCrossbow", 1));
    let body_at = bow.placement().unwrap().to_world([-2.0, 214.1, 0.0]);
    assert!((0..3).all(|k| (body_at[k] - on.p[k]).abs() < 1.0), "{body_at:?} vs {:?}", on.p);
    assert_eq!((a.world.flights.len(), a.world.laid_checks.len()), (flights, checks), "no throw, no line test");
    a.update();
    assert_eq!(a.scripts.vars.get("NewInvItem"), Some("before"));
    // No such part: his place and turn, 750 up.
    let line = a.world.lay_inv_item("SmCrossBow", None, &owner, "'stop' frame 0");
    assert!(line.contains("no part 'SmCrossBow' in 'stop' frame 0"), "{line}");
    let p = a.world.items.objects.last().unwrap().placement().unwrap().position;
    assert_eq!(p, [224700.0, 183000.0, 8910.0]);
}

#[test]
fn killed_before_its_first_update_it_reports_leaving_no_state_as_0() {
    // characters.md rule 16a (Q163, B-8): `bossprig.cs` registers for
    // itself in `Init` and waits for `$5 == 8`; killed before any
    // update, the message is 0 -> 8.
    let mut a = fighter();
    a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
    assert_eq!(a.world.anims[0].character.as_ref().unwrap().state, crate::character::State::None);
    a.world.state_change_notify(&["KQMonster::stateChangeNotify".into(), "gob".into(), "gob".into()], "t");
    assert!(a.world.console_kill("gob").is_ok());
    a.world.state_changes();
    let log = a.take_log().join("\n");
    assert!(log.contains("gob: state 0 -> 8: StateChange to gob"), "{log}");
}

#[test]
fn the_console_kill_dies_as_from_a_hit_once() {
    // The viewer console's `kill` (ours): rule 30's death, no alarm.
    let mut a = fighter();
    a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
    assert_eq!(a.world.console_kill("GOB"), Ok("gob".to_string()));
    let c = a.world.anims[0].character.as_ref().unwrap();
    assert_eq!(c.state, crate::character::State::Die);
    assert_eq!(c.fight.as_ref().unwrap().last_kind, Some(crate::fight::HitKind::Normal));
    assert!(a.world.console_kill("gob").unwrap_err().contains("already dying"));
    assert!(a.world.console_kill("nobody").unwrap_err().contains("no character"));
}

#[test]
fn die_now_skips_the_movement_and_fire_leaves_no_corpse() {
    // Rules 30, 32: `setState <name> Die now`; a Fire kill burns away.
    let mut a = fighter();
    a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
    a.world.anims[0].character.as_mut().unwrap().fight.as_mut().unwrap().last_kind = Some(crate::fight::HitKind::Fire);
    a.test_command("KQMonster::setState gob Die now", "t");
    let log = a.world.fight_log.join("\n");
    assert!(log.contains("Die now: no movement") && log.contains("no corpse (Fire: burnt away)"), "{log}");
    assert!(a.world.anims[0].gone && a.world.corpses.is_empty());
}

#[test]
fn the_hand_weapon_slot_readies_and_puts_away() {
    // inventory.md rule 9, fighting.md rule 39 (M5 5c-5; putting it
    // away with a second click is our stand-in).
    let mut a = with_object("x\n", "x");
    assert_eq!(crate::connor_inventory::ready_hand_weapon(&mut a.world, "INVITEM_Fists").split(':').next(), Some("readies INVITEM_Fists"));
    assert_eq!(a.world.weapon_ready.as_deref(), Some("INVITEM_Fists"));
    assert!(crate::connor_inventory::ready_hand_weapon(&mut a.world, "INVITEM_Fists").starts_with("puts INVITEM_Fists away"));
    assert_eq!(a.world.weapon_ready, None);
}

#[test]
fn weapon_requests_are_taken_standing_or_moving_and_scripts_ask_too() {
    // ranged-weapons.md rules 1-5, 9 (M5 5f-3).
    use crate::weapons::{Ask, Request, WeaponMode};
    let mut a = with_object("x\n", "x");
    let r = |ask: Ask| Request { ask, how: "t".into() };
    // Delete at the start: his fists (no hand weapon carried here).
    let ch = a.world.take_weapon_request(&r(Ask::Draw), Ok(()), false).unwrap();
    assert_eq!((ch.from, ch.to, ch.to_item.as_deref()), (WeaponMode::None, WeaponMode::Hand, Some("INVITEM_Fists")));
    assert_eq!((a.world.weapon_mode, a.world.weapon_ready.as_deref()), (WeaponMode::Hand, Some("INVITEM_Fists")));
    // Delete again: no real ranged weapon: nothing.
    assert!(a.world.take_weapon_request(&r(Ask::Draw), Ok(()), false).is_none());
    // Alt while jumping: dropped, not kept (rule 5).
    assert!(a.world.take_weapon_request(&r(Ask::Away), Err("mode Jump".into()), false).is_none());
    assert_eq!(a.world.weapon_mode, WeaponMode::Hand);
    assert!(a.world.fight_log.join("\n").contains("dropped, he is not standing or moving (mode Jump) (rule 5)"));
    // handsOff: ignored.
    assert!(a.world.take_weapon_request(&r(Ask::Away), Ok(()), true).is_none());
    // A script: setDoMode 4 asks, whatever his state.
    assert_eq!(a.test_command("KQConner::setDoMode 4", "t").as_deref(), Some("0"));
    let req = a.world.weapon_requests.remove(0);
    let ch = a.world.take_weapon_request(&req, Err("mode Special".into()), false).unwrap();
    assert!(ch.script && ch.to == WeaponMode::None && ch.movement.is_none() && a.world.weapon_ready.is_none());
    assert_eq!(a.test_command("KQConner::getDoMode", "t").as_deref(), Some("4"));
    // A script with an optional movement (e.g. Swamp CHEST1.CS `setDoMode 0 rise`).
    assert_eq!(a.test_command("KQConner::setDoMode 0 rise", "t").as_deref(), Some("0"));
    let req = a.world.weapon_requests.remove(0);
    assert_eq!(req.ask, Ask::Script(WeaponMode::Hand, Some("rise".into())));
    let ch = a.world.take_weapon_request(&req, Err("mode Special".into()), false).unwrap();
    assert!(ch.script && ch.to == WeaponMode::Hand && ch.movement.as_deref() == Some("rise"));
}

#[test]
fn the_tile_state_puts_the_weapon_away_itself() {
    // tile-puzzle.md rule 7 (G-1): no request; the mode and the item
    // become none at once; nothing ready: nothing.
    use crate::weapons::{Ask, Request, WeaponMode};
    let mut a = with_object("x\n", "x");
    assert!(a.world.put_weapon_away("t").is_none());
    a.world.take_weapon_request(&Request { ask: Ask::Draw, how: "t".into() }, Ok(()), false).unwrap();
    let ch = a.world.put_weapon_away("t").unwrap();
    assert_eq!((ch.from, ch.to, ch.from_item.as_deref(), ch.to_item), (WeaponMode::Hand, WeaponMode::None, Some("INVITEM_Fists"), None));
    assert_eq!((a.world.weapon_mode, a.world.weapon_ready.clone()), (WeaponMode::None, None));
    assert!(a.world.weapon_requests.is_empty() && !a.world.last_away_ranged);
    assert_eq!(a.test_command("KQConner::getDoMode", "t").as_deref(), Some("4"));
}

#[test]
fn go_home_and_the_radius_commands() {
    // Rules 23, 27, 29.
    let mut a = wanderer(kq8_data::characters::Wander::None);
    assert_eq!(a.test_command("KQMonster::setAlarmRadius gob 4500", "t").as_deref(), Some("0"));
    assert_eq!(a.test_command("KQMonster::setChaseRadius gob 100", "t").as_deref(), Some("0"));
    assert_eq!(a.test_command("KQMonster::setHomeRadius gob 6000", "t").as_deref(), Some("0"));
    let s = a.world.anims[0].character.as_ref().unwrap().ai.as_ref().unwrap().settings.clone();
    assert_eq!((s.alarm_radius, s.chase_radius, s.home_radius), (4500.0, 100.0, 6000.0));
    // goHome: never alarmed until goHome 0.
    a.world.connor_at = Some([0.0, -2000.0, 100.0]);
    assert_eq!(a.test_command("KQMonster::goHome gob", "t").as_deref(), Some("0"));
    watch(&mut a, &[], 40);
    assert!(!a.world.character_log.join("\n").contains("alarmed:"));
    assert_eq!(a.test_command("KQMonster::goHome gob 0", "t").as_deref(), Some("0"));
    watch(&mut a, &[], 46);
    assert!(a.world.character_log.join("\n").contains("alarmed: sees Connor 2000 away"), "{}", a.world.character_log.join("\n"));
}

#[test]
fn patrol_and_random_points() {
    use kq8_data::characters::Wander;
    let kq = kq8_data::kq_text::parse(b"[Gob]\nclassType=KQMonster\nanimFile=g.anm\n");
    let mut s = kq8_data::characters::AiSettings::from_keys(&kq8_data::characters::CharacterKeys::from_section(&kq[0]).unwrap());
    s.wander = Wander::Patrol(vec![[1.0, 0.0, 0.0], [2.0, 0.0, 0.0], [3.0, 0.0, 0.0], [4.0, 0.0, 0.0]]);
    let mut ai = crate::character_ai::Ai::new(s, [0.0; 3], 1300.0, false);
    let (r, _) = ai.make_route([0.0; 3], &mut || 0.5);
    assert_eq!(r.iter().map(|p| p[0]).collect::<Vec<_>>(), [1.0, 2.0, 3.0, 4.0, 3.0, 2.0, 1.0]);
    ai.settings.wander = Wander::Random;
    ai.settings.alarm_radius = 1000.0;
    let mut k = 0.0;
    let (r, _) = ai.make_route([100.0, 200.0, 0.0], &mut || {
        k += 0.25;
        k % 1.0
    });
    assert_eq!(r.len(), 4);
    assert_eq!(r[0], [100.0, 200.0]);
    for p in &r[1..] {
        let d = ((p[0] - 100.0).powi(2) + (p[1] - 200.0).powi(2)).sqrt();
        assert!((2000.0..=3000.0).contains(&d), "{d}");
    }
    ai.has_birth = true;
    assert_eq!(ai.make_route([5.0, 6.0, 0.0], &mut || 0.5).0, [[5.0, 6.0]]);
}

#[test]
fn get_loc_while_playing_feeds_set_home() {
    // objects.md "Script variables, getLoc and move" rule 1: zomtrap.cs
    // runs `getloc zograv3` then `KQMonster::setHome zograv3
    // $KQObject::locOnly`.
    let mut a = wanderer(kq8_data::characters::Wander::None);
    a.world.anims[0].player.base.rotation = kq8_data::objects::rotation([0.1, -0.2, 1.3]);
    assert_eq!(a.test_command("KQObject::getLoc gob", "t").as_deref(), Some("0"));
    let vars = std::mem::take(&mut a.world.vars_out);
    assert_eq!(vars[1], ("KQObject::locOnly".to_string(), "0 0 100".to_string()));
    let loc: Vec<f32> = vars[0].1.split(' ').map(|w| w.parse().unwrap()).collect();
    for (got, want) in loc[3..].iter().zip([0.1, -0.2, 1.3]) {
        assert!((got - want).abs() < 1e-5, "{loc:?}");
    }
    // Connor's turn is his heading (sprgnbow.cs lays the body by it;
    // it was always 0, so the body lay a quarter turn off).
    (a.world.connor_at, a.world.connor_heading) = (Some([224700.0, 183000.0, 8160.0]), -1.57);
    a.test_command("KQObject::getLoc Connor", "t");
    let vars = std::mem::take(&mut a.world.vars_out);
    let loc: Vec<f32> = vars[0].1.split(' ').map(|w| w.parse().unwrap()).collect();
    assert!((loc[5] + 1.57).abs() < 1e-5 && loc[3].abs() < 1e-5 && loc[4].abs() < 1e-5, "{loc:?}");
    assert_eq!(a.test_command("getLoc nobody", "t").as_deref(), Some("1"));
}

#[test]
fn check_distance_is_straight_3d_and_inclusive() {
    // anim-scripts.md rule 31; gob stands at (0, 0, 100).
    let mut a = wanderer(kq8_data::characters::Wander::None);
    a.world.connor_at = Some([300.0, 0.0, 500.0]);
    // 3D distance 500 (300 sideways, 400 up): equal counts as within.
    assert_eq!(a.test_command("checkDistance gob Connor 500", "t").as_deref(), Some("1"));
    assert_eq!(a.test_command("checkDistance Connor gob 499", "t").as_deref(), Some("0"));
    assert_eq!(a.test_command("checkDistance gob 0 0 5100 5000", "t").as_deref(), Some("1"));
    assert_eq!(a.test_command("checkDistance 0 0 0 0 0 5001 5000", "t").as_deref(), Some("0"));
    // Errors leave 0.
    assert_eq!(a.test_command("checkDistance nobody Connor 99999", "t").as_deref(), Some("0"));
    assert_eq!(a.test_command("checkDistance gob 99999", "t").as_deref(), Some("0"));
}

#[test]
fn set_home_never_moves_the_character() {
    let mut a = wanderer(kq8_data::characters::Wander::None);
    assert_eq!(a.test_command("KQMonster::setHome gob 10 20 -1", "t").as_deref(), Some("0"));
    let c = a.world.anims[0].character.as_ref().unwrap();
    assert_eq!(c.ai.as_ref().unwrap().home, [10.0, 20.0, -1.0]);
    assert_eq!(a.world.anims[0].player.base.position, [0.0, 0.0, 100.0]);
}

#[test]
fn characters_are_solid_for_connor_only_with_their_collider_on() {
    let mut a = with_object("x
", "x");
    let mut add = |name: &str, kind: u32, bounds: bool| {
        let mut player = crate::named_anim::tests::still_then_open(name);
        player.movements[0].name = "stop".into();
        let mut c = crate::character::Character::new(false, 0x20, 0.0, false, false, false, 1);
        c.collision_type = kind;
        c.bounds = bounds.then_some(([-350.0, -800.0, 0.0], [350.0, 800.0, 1300.0]));
        a.add_anims([AnimObject { player, script: None, gone: false, character: Some(Box::new(c)), translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
    };
    add("gob", 0x42, true);
    add("wiz", 0xC021, true);
    add("ghost", 0x10, true);
    add("nobox", 0x42, true);
    a.world.anims[3].character.as_mut().unwrap().bounds = None;
    for n in ["gob", "wiz", "ghost", "nobox"] {
        a.world.characters_solid.insert(n.into());
    }
    a.world.characters_in_range.insert("gob".into());
    assert_eq!(a.test_command("move gob 0 5000 0 0 0 0 0", "t").as_deref(), Some("0"));
    a.update();
    a.world.update_character_colliders();
    let names: Vec<&str> = a.world.character_colliders.iter().map(|c| c.name.as_str()).collect();
    // Only 0x10 (traps, which he ignores); no box: never solid.
    assert_eq!(names, ["gob", "wiz"]);
    let gob = &a.world.character_colliders[0];
    assert_eq!((gob.position, gob.radius, gob.height), ([5000.0, 0.0, 0.0], 800.0, 1600.0));
    // Far (collider off) or deleted: no longer solid, logged.
    a.world.characters_solid.remove("gob");
    a.world.anims[1].gone = true;
    a.world.update_character_colliders();
    assert!(a.world.character_colliders.is_empty());
    let log = a.world.character_log.join("
");
    assert!(log.contains("gob: solid for Connor: cylinder radius 800") && log.contains("gob: not solid for Connor: its collider is off"), "{log}");
    assert!(log.contains("wiz: not solid for Connor: deleted") && log.contains("not a creature"), "{log}");
}

#[test]
fn make_translucent_sets_the_value_on_an_animated_object() {
    let mut a = with_object("makeTranslucent water 150\nmakeTranslucent nobody 150\nmakeTranslucent Connor 180\n", "x");
    a.add_anims([AnimObject { player: crate::named_anim::tests::still_then_open("water"), script: None, gone: false, character: None, translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    assert_eq!(a.world.anims[0].translucency, Some(150.0));
    let log = a.take_log().join("\n");
    assert!(log.contains("opacity 0.588, at once") && log.contains("makeTranslucent nobody 150: not an animated object"), "{log}");
    // Connor (Dead City's Shadow fight): kept for the viewer.
    assert_eq!(a.world.connor_translucency, Some(180.0));
    assert!(log.contains("makeTranslucent Connor 180: opacity 0.706"), "{log}");
}

#[test]
fn stats_events_add_and_an_object_below_0_gets_die() {
    let script = "if test $2 == ConnorAction\n sendEvent 0 Connor KQStatsChangeRequestEvent 2 0 0 0 50\n sendEvent 0 $1 KQStatsChangeRequestEvent -3 0 0 0 0\nendif\nif test $2 == Die\n set D::died $1 $3\nendif\n";
    let mut a = with_object(script, "x");
    a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
    a.set_stats("basket1", Stats([2, 0, 0, 0, 0]));
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    a.update();
    let log = a.take_log().join("\n");
    assert_eq!(a.world.connor_stats.map(|c| (c.stats.0, c.level)), Some(([20, 15, 2, 1, 40], 2)), "{log}");
    // interface.md rule 26 (Q149): the level-up sound is the meters'
    // (the viewer's), not played here.
    assert_eq!(a.world.sounds.iter().filter(|s| s.name == crate::stats::LEVEL_UP_SOUND).count(), 0, "{log}");
    assert_eq!(a.world.connor_stats_events, 1);
    assert_eq!(a.world.stats.get("basket1"), Some(&Stats([-1, 0, 0, 0, 0])));
    assert_eq!(a.scripts.vars.get("D::died"), Some("basket1 Normal"), "{log}");
}

#[test]
fn connor_stats_events_are_counted_and_panel_commands_handed_over() {
    let mut a = with_items("setLowerGui 0
setUpperGui 1
setMapGui
set R $Console::Return
getGuiStatus
");
    use crate::panels::Group;
    assert_eq!(
        a.world.gui_orders,
        vec![
            GuiOrder::Set { group: Group::Bottom, on: false, at: "s.cs line 1".into() },
            GuiOrder::Set { group: Group::Top, on: true, at: "s.cs line 2".into() },
            GuiOrder::Status { at: "s.cs line 5".into() },
        ]
    );
    assert_eq!(a.scripts.vars.get("R"), Some("1"), "setMapGui without 0|1: refused");
    // interface.md rule 24: every stats event on Connor counts, even
    // all zeros.
    a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
    let e = |d: &[&str]| Pending { due: 0.0, seq: 0, target: "Connor".into(), kind: "KQStatsChangeRequestEvent".into(), data: d.iter().map(|s| s.to_string()).collect(), from: "test".into() };
    a.stats_change(&e(&["0", "0", "0", "0", "0"]), "");
    a.stats_change(&e(&["-2", "0", "0", "0", "0"]), "");
    assert_eq!((a.world.connor_stats_events, a.world.connor_stats.map(|c| c.stats.0[0])), (2, Some(8)));
}

#[test]
fn set_state_connor_special_is_handed_over_and_his_ends_are_relayed() {
    let script = "if test $2 == ConnorAction\n getEndLoop Connor $1 1\n KQMonster::setState Connor special 'AnimList=bricks.anm,AnimListOn,push'\n KQMonster::setState ogre attack\nendif\nif test $2 == Cue\n set C::heard $5\nendif\n";
    let mut a = with_object(script, "x");
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    assert_eq!(a.world.requests.iter().filter(|r| matches!(r, Request::ConnorSpecial { items, .. } if items == "AnimList=bricks.anm,AnimListOn,push")).count(), 1);
    assert!(a.take_log().join("\n").contains("stub (later milestone, nothing done): KQMonster::setState ogre attack"));
    a.connor_movement_ended("push");
    a.update();
    assert_eq!(a.scripts.vars.get("C::heard"), Some("push"));
}

#[test]
fn a_paddle_runs_its_own_push_by_connors_side() {
    // pushing.md rules 11a-11g with Dead City's numbers.
    let run = |connor: [f32; 3], turn: f32, used: &str| {
        let sources = [("padpush.cs".to_string(), b"set P::a $1\n".to_vec()), ("padpush2.cs".to_string(), b"set P::b $1\n".to_vec())];
        let mut v = Vars::default();
        v.set("DeadCity::Paddle::Used", used.into());
        let mut a = Active::new(v, vec![], vec![], ["Connor".to_string()], sources);
        let at = Placement { rotation: kq8_data::objects::rotation([0.0, 0.0, turn]), position: [175006.0, 58451.0, 1177.0] };
        let mut c = Clickable::plain("paddle2", PADDLE_CLASS, [-50.0, -940.0, 0.0], [20.0, 0.0, 900.0], at, 0x10121);
        c.script = Some("paddle2.cs".into());
        a.world.clickables.push(c);
        a.world.known.insert("paddle2".into());
        a.world.connor_at = Some(connor);
        assert!(a.push_call("paddle2"));
        let moved = a.world.requests.iter().find_map(|r| match r {
            Request::Move { who, position, turn, .. } if who == "Connor" => Some((*position, turn[2])),
            _ => None,
        });
        let special = a.world.requests.iter().find_map(|r| match r {
            Request::ConnorSpecial { items, .. } => Some(items.clone()),
            _ => None,
        });
        let ran = [("padpush.cs", "P::a"), ("padpush2.cs", "P::b")].iter().find_map(|(s, v)| a.scripts.vars.get(v).map(|n| format!("{s} {n}")));
        (moved.unwrap(), special.unwrap(), ran, a.world.collision_type_of("paddle2"))
    };
    // Side A (x smaller on a turn-0, west pedestal): pushccw, padpush.cs.
    let ((p, t), items, ran, ty) = run([174952.0, 57370.0, 1152.0], 0.0, "0");
    assert_eq!((p, t), ([174406.0, 57881.0, 1177.0], PADDLE_QUARTER));
    assert_eq!((items.as_str(), ran.as_deref(), ty), ("AnimList=padpush.anm,AnimListOn,pushccw", Some("padpush.cs paddle2"), Some(0x21)));
    // Side B, the last pedestal: pushoff2, padpush2.cs.
    let ((p, t), items, ran, _) = run([175206.0, 57649.0, 1152.0], 0.0, "3");
    assert_eq!((p, t), ([175576.0, 57941.0, 1177.0], -PADDLE_QUARTER));
    assert_eq!((items.as_str(), ran.as_deref()), ("AnimList=padpush.anm,AnimListOn,pushoff2", Some("padpush2.cs paddle2")));
}

#[test]
fn a_scripted_pushable_gets_push_and_takes_control_or_becomes_a_wall() {
    // Made-up script in the style of the push scripts: removes its
    // push and click bits once.
    let mut a = with_object("if test $2 == Push\n set P::n 1\n KQObject::collisionType $1 -288\nendif\n", "x");
    a.world.objects[0].collision_type = 0x10121;
    assert!(a.push_call("basket1"));
    assert_eq!((a.scripts.vars.get("P::n"), a.world.objects[0].collision_type), (Some("1"), 0x10001));
    // A script that does nothing: still pushable, so a wall from now on.
    let mut b = with_object("echo nothing\n", "x");
    b.world.objects[0].collision_type = 0x10121;
    assert!(!b.push_call("basket1"));
}

#[test]
fn collision_type_updates_state_and_emits_request() {
    let mut a = active("", &[]);
    let name = a.world.doors[0].door.name.clone();
    a.world.doors[0].collision_type = 0x10121;
    assert_eq!(a.test_command(&format!("KQObject::collisionType {name} -256"), "t").as_deref(), Some("0"));
    assert_eq!(a.world.collision_type_of(&name), Some(0x10021));
    assert!(matches!(
        a.world.requests.as_slice(),
        [Request::CollisionType { name: n, collision_type: 0x10021, .. }] if n == &name
    ));
    a.world.requests.clear();
    assert_eq!(a.test_command(&format!("KQObject::collisionType {name} 256"), "t").as_deref(), Some("0"));
    assert_eq!(a.world.collision_type_of(&name), Some(0x10121));
    assert!(matches!(
        a.world.requests.as_slice(),
        [Request::CollisionType { name: n, collision_type: 0x10121, .. }] if n == &name
    ));
    // Re-applying an unchanged bit emits no duplicate request.
    a.world.requests.clear();
    assert_eq!(a.test_command(&format!("KQObject::collisionType {name} 256"), "t").as_deref(), Some("0"));
    assert!(a.world.requests.is_empty());
}

#[test]
fn move_sets_or_adds_along_the_world_axes() {
    let p = Placement { rotation: kq8_data::objects::rotation([0.0, 0.0, 1.57]), position: [100.0, 200.0, 300.0] };
    // Flags 3: both relative; a turn of 0 keeps the turn.
    let (q, note) = moved_placement(p, 3, [0.0, -200.0, -300.0], [0.0; 3]);
    assert_eq!((q.position, q.rotation, note), ([100.0, 0.0, 0.0], p.rotation, None));
    // Flags 0: both absolute.
    let (q, _) = moved_placement(p, 0, [1.0, 2.0, 3.0], [0.0, 0.0, 0.5]);
    assert_eq!((q.position, q.rotation), ([1.0, 2.0, 3.0], kq8_data::objects::rotation([0.0, 0.0, 0.5])));
    // Flags 2: relative turn about Z adds.
    let (q, _) = moved_placement(p, 2, [1.0, 2.0, 3.0], [0.0, 0.0, 0.43]);
    let want = kq8_data::objects::rotation([0.0, 0.0, 2.0]);
    assert!((0..3).all(|i| (0..3).all(|j| (q.rotation[i][j] - want[i][j]).abs() < 1e-5)));
    // In a script: a scripted object moves at once, Connor by request.
    let mut a = with_object("move $1 3 0 -200 -300\nmove Connor 0 1 2 3 0 0 1.57\nmove nobody 0 1 2 3\n", "x");
    let before = a.world.objects[0].player.base.position;
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    assert_eq!(a.world.objects[0].player.base.position, [before[0], before[1] - 200.0, before[2] - 300.0]);
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::Move { who, flags: 0, .. } if who == "Connor")));
    assert!(a.take_log().join("\n").contains("move: unknown object 'nobody'"));
}

#[test]
fn walk_to_point_and_cue_and_walk_exit_become_requests() {
    use crate::connor_auto::{AutoKind, Cue};
    let mut a = with_object(
        "KQConner::walkTo 190800 230100 $1 2 0\nKQConner::runTo 1 2\npointAndCue 188000 230000 9000 $1 3\nwalkExit\nKQConner::walkTo 5\nKQConner::walkTo 1 2 $1 4\n",
        "x",
    );
    // The helper's start ran the script once already (Init).
    a.world.requests.clear();
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    let autos: Vec<_> = a
        .world
        .requests
        .iter()
        .filter_map(|r| if let Request::ConnorAuto { auto, .. } = r { Some(auto.clone()) } else { None })
        .collect();
    assert_eq!(autos.len(), 4);
    // An object without both cue numbers: a console line, no cue.
    assert_eq!(autos[3].cue, None);
    assert_eq!((autos[0].kind, autos[0].target), (AutoKind::Walk { run: false }, [190800.0, 230100.0]));
    assert_eq!(autos[0].cue, Some(Cue { who: "basket1".into(), c: "2".into(), d: "0".into() }));
    // No object named: no cue.
    assert_eq!((autos[1].kind, autos[1].cue.clone()), (AutoKind::Walk { run: true }, None));
    // pointAndCue: z ignored; a missing data word is 0.
    assert_eq!((autos[2].kind, autos[2].target), (AutoKind::Point, [188000.0, 230000.0]));
    assert_eq!(autos[2].cue.as_ref().map(|c| c.d.as_str()), Some("0"));
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::WalkExit { .. })));
    let log = a.take_log().join("\n");
    assert!(log.contains("usage: KQConner::walkTo x y") && log.contains("must have objName"), "{log}");
}

#[test]
fn set_third_person_flips_the_key_lock_and_hands_off_logs_its_frames() {
    let mut a = with_object("setThirdPerson\nhandsOff 1 2\nsetThirdPerson\nhandsOff 0\n", "x");
    a.take_log();
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    let log = a.take_log().join("\n");
    let locked = log.find("first-person key is now locked").expect(&log);
    let allowed = log.find("first-person key is now allowed").expect(&log);
    assert!(locked < allowed, "{log}");
    assert!(log.contains("at most (2 + 1) / 15 s"), "{log}");
    assert!(log.contains("held movement keys sent again"), "{log}");
}

#[test]
fn set_third_person_from_fp_and_set_first_person_and_can_change_fp() {
    let mut a = active("", &[]);
    a.world.world_name = "Daventry".into();
    assert!(a.world.can_change_fp());
    assert!(!a.world.first_person);

    // setThirdPerson while in FP switches to 3P, locks F2, sets WasFirstPerson=1, emits request.
    a.world.set_first_person_state(true);
    a.test_command("setThirdPerson", "cs1");
    assert!(!a.world.first_person);
    assert!(a.world.is_first_person_locked());
    assert!(!a.world.can_change_fp());
    assert!(a.world.vars_out.contains(&("Daventry::SetThirdPerson::WasFirstPerson".into(), "1".into())));
    assert!(matches!(a.world.requests.last(), Some(Request::SetFirstPersonMode { on: false, .. })));

    // Paired setThirdPerson restores FP, unlocks F2, sets WasFirstPerson=0.
    a.world.vars_out.clear();
    a.world.requests.clear();
    a.test_command("setThirdPerson", "cs2");
    assert!(a.world.first_person);
    assert!(!a.world.is_first_person_locked());
    assert!(a.world.can_change_fp());
    assert!(a.world.vars_out.contains(&("Daventry::SetThirdPerson::WasFirstPerson".into(), "0".into())));
    assert!(matches!(a.world.requests.last(), Some(Request::SetFirstPersonMode { on: true, .. })));

    // setFirstPerson when already manually in FP (not forced) flips the lock instead.
    a.world.requests.clear();
    a.test_command("setFirstPerson", "manual");
    assert!(a.world.first_person && a.world.is_first_person_locked());
    assert!(a.world.requests.is_empty());
    a.test_command("setFirstPerson", "manual2");
    assert!(a.world.first_person && !a.world.is_first_person_locked());

    // force_third_person_push / pop save and restore FP.
    let saved = a.world.force_third_person_push("talk");
    assert!(saved && !a.world.first_person && !a.world.can_change_fp());
    assert!(matches!(a.world.requests.last(), Some(Request::SetFirstPersonMode { on: false, .. })));
    a.world.force_third_person_pop(saved, "talk_end");
    assert!(a.world.first_person && a.world.can_change_fp());
    assert!(matches!(a.world.requests.last(), Some(Request::SetFirstPersonMode { on: true, .. })));

    // handsOff and rope_first_person_lock both block can_change_fp.
    a.world.connor_hands_off = true;
    assert!(!a.world.can_change_fp());
    a.world.connor_hands_off = false;
    assert!(a.world.can_change_fp());
    a.world.rope_first_person_lock = true;
    assert!(!a.world.can_change_fp());
}

#[test]
fn batch3_set_first_person_set_rel_damage_pre_special_and_add_immunity() {
    let mut a = with_object(
        "KQConner::setRelDamage 0.5\nKQMonster::preSpecial Connor\nsetFirstPerson\nsetFirstPerson\nKQConner::addImmunity 256\n",
        "x",
    );
    a.world.connor_stats = Some(crate::stats::ConnorStats { stats: Stats([20, 10, 5, 0, 0]), level: 2 });
    a.scripts.vars.set("KQWorld::SwampTime", "0".into());
    a.scripts.vars.set("KQWorld::PoisonTime", "0".into());
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    // setRelDamage 0.5 at level 2 -> CurRelDamage = -10, CurRelHealth = 10.
    assert_eq!(a.scripts.vars.get("CurRelDamage"), Some("-10"));
    assert_eq!(a.scripts.vars.get("CurRelHealth"), Some("10"));
    // preSpecial Connor emitted Request::ConnorPreSpecial.
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorPreSpecial { .. })));
    // Paired setFirstPerson ended back in third person with SetFirstPerson::WasThirdPerson = "0".
    assert_eq!(a.scripts.vars.get("SetFirstPerson::WasThirdPerson"), Some("0"));
    assert!(!a.world.forced_first_person && !a.world.first_person_locked);
    // Unpaired single setFirstPerson queues SetFirstPerson::WasThirdPerson = "1".
    a.world.vars_out.clear();
    a.test_command("setFirstPerson", "single");
    assert!(a.world.vars_out.contains(&("SetFirstPerson::WasThirdPerson".into(), "1".into())));
    assert!(a.world.forced_first_person && a.world.first_person_locked);
    // addImmunity 256 protects against SWAMP (0x100) while keeping POISON (0x40) lethal.
    assert_eq!(a.world.connor_immunities, 256);
    let swamp = crate::water::LiquidSample { flags: kq8_data::envinfo::SWAMP, surface: 500.0, feet: 0.0, moved: true };
    a.connor_liquid(swamp);
    assert_eq!(a.world.connor_stats.unwrap().stats.0[0], 20, "swamp immunity blocks swamp damage");
    let poison = crate::water::LiquidSample { flags: kq8_data::envinfo::POISON, surface: 500.0, feet: 0.0, moved: true };
    a.connor_liquid(poison);
    assert!(a.world.connor_stats.unwrap().stats.0[0] < 0, "poison still hurts despite swamp immunity");
    // preSpecial on a named character flips cut_short and waiting = Some("Stop").
    a.world.anims.push(AnimObject {
        player: crate::named_anim::NamedAnimPlayer::new("hench", vec![], 0, crate::collide::Placement::at([0.0; 3])),
        script: None,
        gone: false,
        character: Some(Box::new(crate::character::Character::new(false, 0, 0.0, false, false, false, 1))),
        translucency: None,
        boulder: None,
        lava_tile: None,
        push_tile: None,
    });
    a.world.anims[0].player.cut_short = false;
    assert_eq!(a.test_command("KQMonster::preSpecial hench", "t").as_deref(), Some("0"));
    assert!(a.world.anims[0].player.cut_short);
    assert_eq!(a.world.anims[0].player.waiting.as_deref(), Some("Stop"));
}

#[test]
fn get_do_mode_answers_empty_hands() {
    // miltrap1.cs: the "no weapon out" branch, not the bow's.
    let script = "if test $2 == ConnorAction
 KQConner::getDoMode
 set M::mode $Console::Return
endif
";
    let mut a = with_object(script, "x");
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    assert_eq!(a.scripts.vars.get("M::mode"), Some("4"));
}

#[test]
fn jump_dir_and_end_jump_answer_from_connors_jump() {
    // miltrap1.cs's two calls (anim-scripts.md rules 28-29).
    let script = "if test $2 == ConnorAction
 KQConner::JumpDir
 set M::dir $Console::Return
 KQConner::endJump
 set M::end $Console::Return
endif
";
    let run = |jump: Option<&'static str>| {
        let mut a = with_object(script, "x");
        a.world.connor_jump = jump;
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        let ends = a.world.requests.iter().filter(|r| matches!(r, Request::EndJump { .. })).count();
        (a.scripts.vars.get("M::dir").map(str::to_string), a.scripts.vars.get("M::end").map(str::to_string), ends, a.take_log().join("\n"))
    };
    let (dir, end, ends, _) = run(Some("backJump"));
    assert_eq!((dir.as_deref(), end.as_deref(), ends), (Some("1"), Some("1"), 1));
    for jump in ["jump", "runJump"] {
        let (dir, end, ends, _) = run(Some(jump));
        assert_eq!((dir.as_deref(), end.as_deref(), ends), (Some("0"), Some("1"), 1), "{jump}");
    }
    // Outside a jump: 0, a console line each, no request.
    let (dir, end, ends, log) = run(None);
    assert_eq!((dir.as_deref(), end.as_deref(), ends), (Some("0"), Some("0"), 0));
    assert!(log.contains("returns 0 if forward, 1 if backward") && log.contains("use when Connor is in the jump state"), "{log}");
}

#[test]
fn cam_loc_fly_and_cut_become_requests() {
    // wtrmwalk.cs and wheeltp1.cs lines, and the end roll rule
    // (written `-.6` as in azrieltp.cs, F-5).
    let mut a = with_object(
        "KQCamera::addCamLoc 190000 230000 10600 1\nKQCamera::flyToCamLoc 186960 228000 10000 2\nKQCamera::flyToCamLoc 1 2 3 4 -.6\nKQCamera::flyToCamLoc 1 2 3\nKQCamera::cutToCamLoc 1 2 3 0.25\nKQCamera::addCamLoc 5 6\n",
        "x",
    );
    a.world.requests.clear();
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    let r = &a.world.requests;
    // The click's own turn comes after the script's requests
    // (clicking.md rule 27).
    assert_eq!(r.len(), 6, "{r:?}");
    assert!(matches!(&r[5], Request::ClickTurn { name, .. } if name == "basket1"));
    assert!(matches!(&r[0], Request::CamSpot { spot, newlist: true, .. } if *spot == [190000.0, 230000.0, 10600.0]));
    assert!(matches!(&r[1], Request::CamFly { seconds: Some(s), end_roll: None, .. } if *s == 2.0));
    assert!(matches!(&r[2], Request::CamFly { end_roll: Some(e), .. } if (*e + 0.6).abs() < 1e-6));
    assert!(matches!(&r[3], Request::CamFly { seconds: None, end_roll: None, .. }));
    assert!(matches!(&r[4], Request::CamCut { roll, .. } if *roll == 0.25));
    assert!(a.take_log().join("\n").contains("usage: KQCamera::addCamLoc x y z"));
}

#[test]
fn change_bmp_keeps_the_last_pair_and_normal_drops_it() {
    // characters.md rule 4a; tileshow.cs's lines (batch 2 D-6).
    let mut a = with_object("KQObject::changeBmp tile21 tilea.bmp tileacl.bmp\nKQObject::changeBmp nosuch a.bmp b.bmp\nKQObject::changeBmp tile21\n", "x");
    a.world.known.insert("tile21".into());
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    assert_eq!(a.world.bmp_swaps.get("tile21"), Some(&vec![("tilea.bmp".to_string(), "tileacl.bmp".to_string())]));
    let log = a.take_log().join("\n");
    assert!(log.contains("cannot find 'nosuch'") && log.contains("usage: KQObject::changeBmp"), "{log}");
    let mut b = with_object("KQObject::changeBmp tile21 tilea.bmp tileacl.bmp\nKQObject::changeBmp tile21 tilea.bmp tilea.bmp\nKQObject::changeBmp Tile21 Normal\n", "x");
    b.world.known.insert("tile21".into());
    b.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    assert!(b.world.bmp_swaps.is_empty());
}

#[test]
fn get_loc_kqcamera_reads_and_updates_camera_pose() {
    // Barren gong bridge puzzle (`gsetup.cs` line 22 & `dockup.cs` line 3):
    // `getLoc KQCamera` must populate `$KQObject::loc` / `locOnly` with the
    // camera's current position and angles, and `move KQCamera` must keep
    // them in sync within the same script run.
    let gsetup = b"getLoc KQCamera\nset Barren::Gong::CamHold $KQObject::loc\n";
    let dockup = b"move KQCamera 0 185090 244300 7015 -0.2 0 -3.14\nmove KQCamera 3 10 -20 5 0.3 0 0\ngetLoc KQCamera\n";
    let mut a = Active::new(
        Vars::default(),
        vec![],
        vec![],
        ["Connor".into()],
        [("gsetup.cs".into(), gsetup.to_vec()), ("dockup.cs".into(), dockup.to_vec())],
    );
    a.world.camera_at = Some([185715.0, 233860.0, 7025.0]);
    a.world.camera_angles = [-0.2, 0.0, 0.1];

    assert!(a.run_script("gsetup.cs", &[]));
    assert_eq!(a.scripts.vars.get("KQObject::locOnly"), Some("185715 233860 7025"));
    assert_eq!(a.scripts.vars.get("KQObject::loc"), Some("185715 233860 7025 -0.2 0 0.1"));
    assert_eq!(a.scripts.vars.get("Barren::Gong::CamHold"), Some("185715 233860 7025 -0.2 0 0.1"));
    assert_eq!(a.world.place_of("KQCamera").map(|p| p.position), Some([185715.0, 233860.0, 7025.0]));

    // Move absolutely, then relatively, then read back.
    assert!(a.run_script("dockup.cs", &[]));
    assert_eq!(a.scripts.vars.get("KQObject::locOnly"), Some("185100 244280 7020"));
    let loc: Vec<f32> = a.scripts.vars.get("KQObject::loc").unwrap().split_whitespace().map(|s| s.parse().unwrap()).collect();
    assert_eq!(loc.len(), 6);
    assert!((loc[3] - 0.1).abs() < 1e-4 && loc[4].abs() < 1e-4 && (loc[5] + 3.14).abs() < 1e-4, "{loc:?}");
}

#[test]
fn swamp_tile_reveal_gas_puffs_and_touch_damage_follow_rules_37_to_40() {
    use crate::swamp_tile::{SwampTile, DEFAULT_DAM_FACTOR};
    let mut a = Active::new(
        Vars::default(),
        vec![],
        vec![],
        ["Connor".into(), "tile02".into(), "tile00".into(), "tile13".into()],
        [("fiensafe.cs".into(), b"# safe tile\n".to_vec())],
    );
    a.world.connor_stats = Some(crate::stats::ConnorStats { stats: Stats([16, 10, 5, 0, 0]), level: 2 });
    a.scripts.vars.set("Swamp::Tile::PowerOn", "true".into());
    a.scripts.vars.set("Swamp::Tile::SwitchOn", "true".into());

    // Safe gas trap tile (heightNum=1 -> +750) with fiensafe.cs; unsafe gastrap2 (heightNum=1 -> +750) & stump2 (heightNum=13 -> +1250) without script.
    for (name, h, script, x) in [
        ("tile02", 1, Some("fiensafe.cs"), 50000.0),
        ("tile00", 1, None, 50000.0),
        ("tile13", 13, None, 52000.0),
    ] {
        a.world.swamp_tiles.insert(name.into(), SwampTile::new(name, h, DEFAULT_DAM_FACTOR));
        let mut c = Clickable::plain(
            name,
            crate::swamp_tile::CLASS,
            [-500.0, -500.0, 0.0],
            [500.0, 500.0, 100.0],
            Placement::at([x, 90000.0, 1000.0]),
            0x4021,
        );
        c.script = script.map(str::to_string);
        c.accepts_inventory = Some("INVITEM_Rock".into());
        a.world.clickables.push(c);
    }
    a.world.reveal_objects = vec!["tile02".into(), "tile00".into(), "tile13".into()];

    // Reveal True highlights only safe tile02 (2 pairs); unsafe tile00 & tile13 stay untouched.
    a.world.reveal_calls = vec![("tile02".into(), true), ("tile00".into(), true), ("tile13".into(), true)];
    a.update();
    assert!(a.world.swamp_tiles["tile02"].revealed);
    assert!(!a.world.swamp_tiles["tile00"].revealed);
    assert_eq!(a.world.bmp_swaps.get("tile02").map(Vec::len), Some(2));
    assert!(!a.world.bmp_swaps.contains_key("tile00"));
    a.world.reveal_calls = vec![("tile02".into(), false)];
    a.update();
    assert!(!a.world.swamp_tiles["tile02"].revealed);
    assert!(!a.world.bmp_swaps.contains_key("tile02"));

    // 0-damage rock hits while armed: safe tile02 puffs nothing, unsafe tile00 & tile13 spawn auto-deleted swmpgas.kqs at +750 / +1250.
    a.world.swamp_tile_hits = vec![
        ("tile02".into(), "Connor".into()),
        ("tile00".into(), "Connor".into()),
        ("tile13".into(), "Connor".into()),
    ];
    a.update();
    assert_eq!(a.world.anims.len(), 2);
    assert_eq!(a.world.anims[0].player.base.position[2], 1750.0);
    assert!(a.world.anims[0].player.delete_when_done && a.world.anims[0].player.once);
    assert_eq!(a.world.anims[1].player.base.position[2], 2250.0);

    // Unarmed (PowerOn false) produces no gas puff.
    a.scripts.vars.set("Swamp::Tile::PowerOn", "false".into());
    a.world.swamp_tile_hits = vec![("tile00".into(), "Connor".into())];
    a.update();
    assert_eq!(a.world.anims.len(), 2);

    // Armed Connor touch: spawns gas, subtracts 9 directly + 1 Fire hit (16 -> 6 or 7), then >2.0 s cooldown resets on continuous touch!
    a.scripts.vars.set("Swamp::Tile::PowerOn", "true".into());
    a.connor_touch("tile00", [0.0, 0.0, 1.0], 5);
    assert_eq!(a.world.anims.len(), 3);
    let hp_after_first = a.world.connor_stats.unwrap().stats.0[0];
    assert!(!a.world.connor_dying && (6..=7).contains(&hp_after_first), "expected direct -9 + 1 Fire roll in 6..=7: got {hp_after_first}");
    // Touching again after 1.5 s: resets last_touch, no blast.
    for _ in 0..22 {
        a.update();
    }
    a.connor_touch("tile00", [0.0, 0.0, 1.0], 5);
    assert_eq!(a.world.connor_stats.unwrap().stats.0[0], hp_after_first);
    // Wait 2.1 s (32 updates) without touching -> next touch blasts again and kills Connor (Fire).
    for _ in 0..32 {
        a.update();
    }
    a.world.requests.clear();
    a.connor_touch("tile00", [0.0, 0.0, 1.0], 5);
    assert!(a.world.connor_dying);
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorDies { kind: crate::fight::HitKind::Fire, .. })));
}

#[test]
fn set_state_connor_tile2_emits_request() {
    let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".into()], []);
    a.test_command("KQMonster::setState Connor Tile2", "test");
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorTile2 { .. })));
}

#[test]
fn mandragores_link_snap_repel_laugh_sink_rebirth_and_tree_death() {
    use crate::fight::{Fight, HitKind};
    use crate::mandragore::{MandragorRoot, MandragorTree, RootPhase};
    use crate::named_anim::tests::{movement, still_then_open};
    use kq8_data::characters::{AiSettings, CharacterKeys, MANDRAGORE_TYPE};

    let mut a = with_object("x\n", "x");
    a.set_connor_stats(crate::stats::ConnorStats { stats: crate::stats::Stats([150, 10, 0, 0, 0]), level: 1 });
    let make_keys = |text: &[u8]| CharacterKeys::from_section(&kq8_data::kq_text::parse(text)[0]).unwrap();
    let tree_k = make_keys(b"[M]\nclassType=KQMandragorTree\nanimFile=mandrg.anm\nalarmRadius=15000\ndeadDts=mt_dead.kqs\n");
    let root_k = make_keys(b"[R]\nclassType=KQMandragorRoot\nanimFile=mandroot.anm\nalarmRadius=15000\ntooClose=700\nrepelDist=800\n");

    let mut tp = still_then_open("mand3t");
    tp.movements = vec![
        movement("stop", 0.0, 1.0, true, false, vec![]),
        movement("laugh", 0.0, 3.0, false, false, vec![]),
        movement("die", 0.0, 3.0, false, false, vec![]),
        movement("firedie", 0.0, 3.0, false, false, vec![]),
    ];
    let tpos = [10_000.0, 10_000.0, 500.0];
    tp.base.position = tpos;
    let mut tc = crate::character::Character::new(false, 0x20, 0.0, false, false, true, 1);
    tc.collision_type = MANDRAGORE_TYPE;
    tc.mandragore_tree = Some(MandragorTree::new(0, 2));
    let mut ts = crate::fight::tests::settings([300, 25, 0, 15, 20_000], 1.0);
    ts.dead_dts = Some("mt_dead.kqs".into());
    tc.fight = Some(Fight::new(ts));
    let mut tai = AiSettings::from_keys(&tree_k);
    tai.team = Some("mand3".into());
    tai.alarm_radius = 15_000.0;
    tc.ai = Some(crate::character_ai::Ai::new(tai, tpos, 1960.0, false));

    let mk_root = |name: &str, offset: [f32; 3], seed: u64| {
        let mut rp = still_then_open(name);
        rp.movements = vec![
            movement("stop", 0.0, 1.0, true, false, vec![]),
            movement("birth", 0.0, 3.0, false, false, vec![]),
            movement("die", 0.0, 3.0, false, false, vec![]),
        ];
        let mut rc = crate::character::Character::new(false, 0x20, 0.0, false, false, true, seed);
        rc.collision_type = MANDRAGORE_TYPE;
        rc.mandragore_root = Some(MandragorRoot::new(offset, 0.25, 700.0, 800.0));
        rc.fight = Some(Fight::new(crate::fight::tests::settings([250, 15, 0, 30, 0], 1.0)));
        let mut rai = AiSettings::from_keys(&root_k);
        rai.team = Some("mand3".into());
        rai.alarm_radius = 15_000.0;
        rc.ai = Some(crate::character_ai::Ai::new(rai, tpos, 2140.0, false));
        AnimObject { player: rp, script: None, gone: false, character: Some(Box::new(rc)), translucency: None, boulder: None, lava_tile: None, push_tile: None }
    };
    a.add_anims([
        AnimObject { player: tp, script: None, gone: false, character: Some(Box::new(tc)), translucency: None, boulder: None, lava_tile: None, push_tile: None },
        mk_root("mand3l", [-600.0, -1000.0, 0.0], 2),
        mk_root("mand3r", [600.0, -1000.0, 0.0], 3),
    ]);
    for n in ["mand3t", "mand3l", "mand3r"] {
        a.world.characters_in_range.insert(n.into());
        a.world.characters_solid.insert(n.into());
    }
    a.world.init_mandragores();

    assert_eq!(a.world.anims[1].player.base.position, [9400.0, 9000.0, 500.0]);
    assert_eq!(a.world.anims[2].player.base.position, [10_600.0, 9000.0, 500.0]);
    assert!(!a.world.anims[0].character.as_ref().unwrap().gravity);
    assert!(!a.world.anims[1].character.as_ref().unwrap().gravity);

    // 0-damage hit on root sends parent tree to Special laugh without hitting tree itself.
    a.world.hit_character(1, "Connor", 0, HitKind::Projectile);
    assert_eq!(a.world.anims[0].character.as_ref().unwrap().state, crate::character::State::Special);
    assert_eq!(a.world.anims[0].player.movement_name(), "laugh");

    // Root repels Connor when within tooClose (700), keeping Z, skipping while Special.
    a.update();
    a.world.connor_at = Some([9400.0, 8800.0, 555.0]);
    a.world.requests.clear();
    a.world.check_mandragore_repel(1, "test");
    let repel = a.world.requests.iter().find_map(|r| match r {
        Request::ConnorRepel { position, .. } => Some(*position),
        _ => None,
    });
    assert_eq!(repel.map(|p| p[2]), Some(555.0));
    a.world.requests.clear();
    a.world.connor_state = Some(crate::character::state_number::SPECIAL);
    a.world.check_mandragore_repel(1, "in special");
    assert!(a.world.requests.is_empty());
    a.world.connor_state = None;

    // Killing one root sinks it, sets tree rootDownCount=1 & noTurn=true, then rebirths & restores.
    a.world.character_dies(1, HitKind::Normal, false);
    assert_eq!(a.world.anims[1].character.as_ref().unwrap().mandragore_root.as_ref().unwrap().phase, RootPhase::Sinking);
    assert_eq!(a.world.anims[1].character.as_ref().unwrap().collision_type, 0);
    assert_eq!(a.world.anims[0].character.as_ref().unwrap().mandragore_tree.as_ref().unwrap().root_down_count, 1);
    assert!(a.world.anims[0].character.as_ref().unwrap().no_turn);

    for _ in 0..25 {
        a.update();
        a.world.characters_ai(&FlatGround, &[], &[]);
    }
    let r1 = a.world.anims[1].character.as_ref().unwrap();
    assert_eq!(r1.mandragore_root.as_ref().unwrap().phase, RootPhase::Alive);
    assert_eq!((r1.collision_type, r1.collision_mask), (0x4042, 0x201f));
    assert_eq!(a.world.anims[0].character.as_ref().unwrap().mandragore_tree.as_ref().unwrap().root_down_count, 0);
    assert!(!a.world.anims[0].character.as_ref().unwrap().no_turn);

    // Tree death on Fire still awards 20,000 XP, leaves solid mt_dead.kqs corpse, and kills roots permanently (0 XP).
    a.world.character_dies(0, HitKind::Fire, false);
    for _ in 0..15 {
        a.update();
    }
    assert!(a.world.anims[0].gone && a.world.anims[1].gone && a.world.anims[2].gone);
    let cs = a.world.connor_stats.unwrap();
    assert_eq!((cs.level, cs.stats.0[4]), (4, 19_930));
    assert!(a.world.fight_log.iter().any(|l| l.contains("Connor gets its experience 20000")));
    assert_eq!(a.world.corpses.len(), 1);
    assert_eq!((a.world.corpses[0].shape.as_str(), a.world.corpses[0].solid), ("mt_dead.kqs", true));
}

#[test]
fn set_hidden_on_a_plain_placed_object_overrides_its_file() {
    let mut a = with_object("KQObject::setHidden Table 1\nKQObject::setHidden nosuch 1\n", "x");
    a.world.known.insert("table".into());
    assert!(!a.world.hidden_now("Table", false));
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    assert!(a.world.hidden_now("Table", false));
    assert!(a.take_log().join("\n").contains("setHidden: unknown object 'nosuch'"));
    let mut b = with_object("KQObject::setHidden Table 0\n", "x");
    b.world.known.insert("table".into());
    b.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    assert!(!b.world.hidden_now("Table", true), "a script's 0 wins over hidden=1");
}

#[test]
fn load_kq_while_playing_brings_a_prepared_copy_in_once() {
    let mut a = with_object("loadKQ waterfa2.kq\nloadKQ waterfa2.kq\nloadKQ other.kq\nloadKQ x.kq name 1 2 3\n", "x");
    a.set_dormant([("WATERFA2.KQ".to_string(), "waterfall2".to_string(), None)]);
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    let loads: Vec<&Request> = a.world.requests.iter().filter(|r| matches!(r, Request::Load { .. })).collect();
    assert_eq!(loads.len(), 1);
    assert!(a.world.known.contains("waterfall2"));
    assert_eq!(a.world.came_in_files(), vec!["waterfa2.kq".to_string()]);
    let log = a.take_log().join("\n");
    assert!(log.contains("loadKQ waterfa2.kq: no copy prepared") && log.contains("loadKQ other.kq: no copy prepared") && log.contains("a name or position while playing"), "{log}");
}

#[test]
fn only_objects_whose_movement_place_or_collision_changed_are_kept() {
    // K-1 (world-change.md rule 12), as `bricks.cs`: a move and a
    // collision type change; then a new movement.
    let mut a = with_object("if test $2 == ConnorAction
 move $1 3 0 -200 -300
 KQObject::collisionType $1 -32
endif
", "x");
    assert!(a.world.kept_states().is_empty(), "nothing changed yet");
    let start = a.world.objects[0].player.base.position;
    let movement = a.world.objects[0].player.movement_name().to_string();
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    let kept = a.world.kept_states();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0].name, "basket1");
    assert_eq!(kept[0].placement.position, [start[0], start[1] - 200.0, start[2] - 300.0]);
    assert_eq!(kept[0].collision_type, Some(1));
    assert_eq!(kept[0].movement, movement, "same movement: kept for its place");
    a.world.objects[0].player.start("open");
    a.world.objects[0].player.phase = 0.5;
    let kept = a.world.kept_states();
    assert_eq!((kept[0].movement.as_str(), kept[0].phase), ("open", 0.5));
    // Deleted: not kept.
    a.world.objects[0].gone = true;
    assert!(a.world.kept_states().is_empty());
}

#[test]
fn a_move_event_to_an_object_moves_it_with_the_move_flags() {
    // objects.md "Loops that move the whole object" rule 3 (D-1): flags
    // 1 add the position, the 8th number is ignored; 0 places it.
    let mut a = with_object("if test $2 == ConnorAction
 sendEvent 0 $1 KQMoveEvent 3 0 0 -2.5 0 0 0 9
 sendEvent 0 $1 KQMoveEvent 1 10 0 0 0 0 0 0
endif
", "x");
    let start = a.world.objects[0].player.base.position;
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    a.update();
    let moved = a.world.objects[0].player.base.position;
    assert_eq!(moved, [start[0] + 10.0, start[1], start[2] - 2.5], "{:?}", a.take_log());
    // From its own cue, a relative move is not applied (Q176 stand-in).
    a.world.queue.send(a.world.now(), 0.0, "basket1", "KQMoveEvent", &["3".into(), "0".into(), "0".into(), "5".into()], "a cue of basket1");
    a.update();
    assert_eq!(a.world.objects[0].player.base.position[2], start[2] - 2.5);
    assert!(a.take_log().join("\n").contains("not applied, our loops leave no leftover"));
}

#[test]
fn batch_2_small_commands() {
    // D-7: fighting.md rule 23 (the tower's lines), camera.md
    // setCamRelConner, object-lighting.md rule 37.
    let mut a = with_object("", "x");
    a.test_command("KQMonster::setReactPercent Connor 0.21", "t");
    a.test_command("KQMonster::setSpecialReact Connor reactback 0.48", "t");
    assert_eq!(a.world.connor_react, (Some(0.21), Some(("reactback".to_string(), 0.48))));
    a.test_command("KQMonster::setReactPercent Connor -1", "t");
    a.test_command("KQMonster::setSpecialReact Connor none -1", "t");
    assert_eq!(a.world.connor_react, (None, None), "back to his own 0.5");
    for clear in ["none", "null"] {
        a.test_command("KQMonster::setSpecialReact Connor reactback 0.48", "t");
        assert_eq!(a.test_command(&format!("KQMonster::setSpecialReact Connor {clear}"), "t").as_deref(), Some("0"));
        assert_eq!(a.world.connor_react.1, None, "clearing needs no percent (towSklTp.cs Off)");
    }
    assert_eq!(a.test_command("KQMonster::setSpecialReact Connor reactback", "t").as_deref(), Some("1"), "a short line is refused");
    a.world.connor_at = Some([1000.0, 2000.0, 300.0]);
    a.world.connor_heading = 0.0;
    a.test_command("KQCamera::setCamRelConner 1500 0", "t");
    let vars = std::mem::take(&mut a.world.vars_out);
    assert_eq!(vars, vec![("KQCamera::newLoc".to_string(), "1000 3500 300".to_string()), ("KQCamera::pointAt".to_string(), "1000 2000 300".to_string())]);
    // Q219: setCamRelObj shares the exact +Y base formula.
    // Barren gong4: dirZ = 0, dist = 3000, zDir = PI -> 3000 units south (-Y).
    a.world.clickables.push(Clickable::plain("gong4", "KQAnimObject", [-100.0; 3], [100.0; 3], Placement { rotation: kq8_data::objects::rotation([0.0, 0.0, 0.0]), position: [185203.0, 255973.0, 6800.0] }, 33));
    a.world.known.insert("gong4".into());
    a.test_command("KQCamera::setCamRelObj gong4 3000 3.14159265", "t");
    let vars = std::mem::take(&mut a.world.vars_out);
    assert_eq!(vars, vec![("KQCamera::newLoc".to_string(), "185203 252973 6800".to_string()), ("KQCamera::pointAt".to_string(), "185203 255973 6800".to_string())]);
    // Rotated object: dirZ = +PI/2 turns +Y to (-1, 0, 0) (west).
    a.world.clickables.push(Clickable::plain("rot_obj", "KQAnimObject", [-100.0; 3], [100.0; 3], Placement { rotation: kq8_data::objects::rotation([0.0, 0.0, std::f32::consts::FRAC_PI_2]), position: [1000.0, 2000.0, 300.0] }, 33));
    a.world.known.insert("rot_obj".into());
    a.test_command("KQCamera::setCamRelObj rot_obj 1000 0", "t");
    let vars = std::mem::take(&mut a.world.vars_out);
    assert_eq!(vars, vec![("KQCamera::newLoc".to_string(), "0 2000 300".to_string()), ("KQCamera::pointAt".to_string(), "1000 2000 300".to_string())]);
    a.test_command("KQObject::lightOnFire basket1 1", "t");
    assert!(a.world.on_fire.contains("basket1"));
    a.test_command("KQObject::lightOnFire basket1 0", "t");
    assert!(a.world.on_fire.is_empty());
}

#[test]
fn a_copy_brought_in_then_deleted_is_not_kept_with_the_world() {
    // world-change.md rule 12: deleted objects are not in the kept world.
    let mut a = with_object("loadKQ waterfa2.kq
loadKQ watrfsn2.kq
deleteObject waterfall2
", "x");
    a.set_dormant([
        ("waterfa2.kq".to_string(), "waterfall2".to_string(), None),
        ("watrfsn2.kq".to_string(), "Waterfall2Sound".to_string(), None),
    ]);
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    assert_eq!(a.world.came_in_files(), vec!["watrfsn2.kq".to_string()]);
}

#[test]
fn an_event_to_an_object_still_coming_in_waits_for_it() {
    // objects.md "Where a world's objects come from" rule 6: the object
    // is in the world at once; ours is handed over after the update, so
    // `sendEvent 0` on the next line (the Wizard's `Map1`) is held.
    let mut a = with_object("loadKQ magicmap.kq\nsendEvent 0 magicmap KQAnimPlayEvent open\n", "x");
    a.set_dormant([("MAGICMAP.KQ".to_string(), "magicmap".to_string(), None)]);
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    a.update();
    let log = a.take_log().join("\n");
    assert!(log.contains("KQAnimPlayEvent open to magicmap") && log.contains("held until then"), "{log}");
    a.add_anims([AnimObject { player: crate::named_anim::tests::still_then_open("magicmap"), script: None, gone: false, character: None, translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
    a.loaded("magicmap");
    let log = a.take_log().join("\n");
    assert!(log.contains("handed over now") && log.contains("KQAnimPlayEvent open to object magicmap"), "{log}");
    a.loaded("magicmap");
    assert!(!a.take_log().join("\n").contains("handed over now"), "once");
}

#[test]
fn a_character_loaded_while_playing_gets_init_then_and_can_be_clicked() {
    // Daventry's raven `Ravens` (`stngrl.cs`: loadKQ ravensrh.kq): its
    // click box is made at the start, off: no Init at the start, no
    // click; the load switches it on.
    let mut a = with_object("if test $2 == ConnorAction\n loadKQ rav.kq\nendif\n", "x");
    a.world.sources.insert("rav.cs".into(), b"if test $2 == Init\n set R::init $1\nelse if test $2 == ConnorAction\n set R::clicked $1\nendif\nendif\n".to_vec());
    let mut rav = Clickable::plain("Ravens", "KQMonster", [-100.0; 3], [100.0; 3], Placement::at([0.0, 500.0, 0.0]), 0xC022);
    rav.script = Some("rav.cs".into());
    rav.gone = true;
    a.world.clickables.push(rav);
    a.set_dormant([("rav.kq".to_string(), "Ravens".to_string(), Some("rav.cs".to_string()))]);
    a.start();
    assert_eq!(a.scripts.vars.get("R::init"), None, "no Init before the load");
    a.click("Ravens", [0.0, 0.0, 0.0], 2350.0, None);
    assert_eq!(a.scripts.vars.get("R::clicked"), None, "not clickable before the load");
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    a.update();
    assert_eq!(a.scripts.vars.get("R::init"), Some("Ravens"));
    a.click("Ravens", [0.0, 0.0, 0.0], 2350.0, None);
    assert_eq!(a.scripts.vars.get("R::clicked"), Some("Ravens"));
}

#[test]
fn load_kq_while_playing_calls_init_at_once_and_refuses_a_name_in_use() {
    // objects.md "Where a world's objects come from" rule 6 (Q90 b, d).
    let mut a = with_object("loadKQ new.kq\nset T::after $W::init\nloadKQ dup.kq\n", "x");
    a.world.sources.insert("new.cs".into(), b"if test $2 == Init\n set W::init $1\nendif\n".to_vec());
    a.world.sources.insert("again.cs".into(), b"loadKQ dup.kq\n".to_vec());
    a.set_dormant([
        ("new.kq".to_string(), "newthing".to_string(), Some("new.cs".to_string())),
        ("dup.kq".to_string(), "basket1".to_string(), None),
    ]);
    a.world.known.insert("basket1".into());
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    // Init ran during the loadKQ line, before the next line.
    assert_eq!(a.scripts.vars.get("T::after"), Some("newthing"));
    let log = a.take_log().join("\n");
    assert!(log.contains("ERROR loadKQ dup.kq: a live object already has that name (basket1)"), "{log}");
    assert!(!a.world.requests.iter().any(|r| matches!(r, Request::Load { name, .. } if name == "basket1")));
    // Deleted in the same event: still refused; free in the next one.
    let mut b = with_object("if test $2 == ConnorAction\n deleteObject basket1\n loadKQ dup.kq\nendif\n", "x");
    b.world.sources.insert("again.cs".into(), b"loadKQ dup.kq\n".to_vec());
    b.set_dormant([("dup.kq".to_string(), "basket1".to_string(), None)]);
    b.world.known.insert("basket1".into());
    b.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    assert!(b.take_log().join("\n").contains("deleted in this same event"));
    b.scripts.call("again.cs", &[], &mut b.world);
    assert!(b.world.requests.iter().any(|r| matches!(r, Request::Load { name, .. } if name == "basket1")));
}

/// A made-up script in the style of `fishies.cs` (not a copy).
const FISH: &str = "if test $2 == Init\n set F::init $1\nendif\nif test $2 == ConnorAction\n if test $F::full == true\n  set F::full false\n  sendEvent 1.0 $1 KQCueEvent 1 0\n  deleteObject $1\n  KQSound::play eat.aud\n  sendEvent 0 Connor KQStatsChangeRequestEvent 2 0 0 0 0\n endif\nendif\n";

fn with_clickables(script: Option<&str>) -> Active {
    let mut fish = Clickable::plain("fishies.01", "KQAnimObject", [-200.0, -200.0, 0.0], [200.0, 200.0, 300.0], Placement::at([0.0; 3]), 33);
    fish.script = script.map(|_| "fish.cs".to_string());
    let sources = [("fish.cs".to_string(), FISH.as_bytes().to_vec())];
    let mut v = Vars::default();
    v.set("F::full", "true".into());
    let mut a = Active::new(v, vec![], vec![fish], ["Connor".to_string()], sources);
    a.start();
    a
}

/// `prscbolt.kq` with `scbolt.kqs`'s `BOUNDS.KQ` box (data).
fn scbolt() -> kq8_data::characters::ProjectileKeys {
    let mut p = kq8_data::characters::ProjectileKeys::from_section(&kq8_data::kq_text::parse(b"[Arrow]\nclassType=KQProjectile\nshapeName=scbolt.kqs\nvelocity=8000\nmaxDistance=18000\nmeshName=arrow\n")[0]).unwrap();
    p.bounds = Some(([-50.0, 0.0, 0.0], [50.0, 470.0, 50.0]));
    p
}

/// One bolt update, with the flat ground at 100.
fn fly(a: &mut Active) {
    a.world.bolts_step(&FlatGround, &[], &[]);
}

/// Daventry's `prhammer.kq` with `hammer.kqs`'s `BOUNDS.KQ` box (data).
fn prhammer() -> kq8_data::characters::ProjectileKeys {
    let mut p = kq8_data::characters::ProjectileKeys::from_section(&kq8_data::kq_text::parse(b"[Hammer]\nclassType=KQHammer\nshapeName=hammer.kqs\nvelocity=24000\nmaxDistance=15000\nmeshName=hammer\nmodifier=30\nminDamage=0\nmaxDamage=300\n")[0]).unwrap();
    p.bounds = Some(([-90.0, 370.0, 0.0], [80.0, 470.0, 70.0]));
    p
}

#[test]
fn the_hammer_s_damage_is_capped_then_raised() {
    // azriel-hammer.md rule 8 and "Do not reproduce" (the order kept).
    assert_eq!(crate::fight::hammer_damage(30, 10, 0, 300), 40);
    assert_eq!(crate::fight::hammer_damage(30, 400, 0, 300), 300);
    assert_eq!(crate::fight::hammer_damage(0, 10, 0, 0), 0, "a world without the keys: 0");
    assert_eq!(crate::fight::hammer_damage(30, 10, 50, 20), 50, "a minimum above the maximum wins");
}

#[test]
fn the_hammer_hits_one_character_flies_back_and_is_caught() {
    // azriel-hammer.md rules 7-9 (M6 6b-2): Connor 5,000 south of gob,
    // a second character behind gob on the same line.
    let mut a = fighter();
    a.world.anims[0].character.as_mut().unwrap().collision_type = 0x42;
    a.world.characters_solid.insert("gob".into());
    let mut second = a.world.anims[0].clone();
    second.player.name = "gob2".into();
    second.player.base.position = [0.0, 3000.0, 100.0];
    a.world.anims.push(second);
    a.world.characters_solid.insert("gob2".into());
    a.world.connor_at = Some([0.0, -5000.0, 100.0]);
    a.world.launch_bolt("Connor", "prhammer.kq", &prhammer(), [0.0, -4400.0, 1300.0], [0.0, 5000.0, 1300.0], 10, "test");
    assert_eq!(a.world.bolts[0].name, "hammer1");
    for _ in 0..12 {
        fly(&mut a);
    }
    assert!(a.world.bolts.is_empty(), "back in his hands");
    let log = a.world.fight_log.join("\n");
    assert!(log.contains("touches gob at") && log.contains("a hit of 40 (modifier 30 + ranged damage 10 = 40, capped at 300, at least 0: 40), Projectile"), "{log}");
    assert!(!log.contains("touches gob2"), "one thing only: {log}");
    // Out: 1,600 per update; the touch in update 3 (cylinder at y −1,035
    // minus the ball): put back at its place after update 2.
    assert!(log.contains("hammer1: turns back (its touch) at (") && log.contains(", -1200, 1300), its place at the start of the update; 3200 flown out, range back 3200 (its count 4800 - one step 1600: back to its start point)"), "{log}");
    // Back to its start point, where Connor stands: he catches it.
    assert!(log.contains("hammer1 update 6 (back): touches Connor at") && log.contains("hammer1: the way back ends (touching Connor)"), "{log}");
    assert_eq!(a.world.hammers_back.len(), 1);
    assert_eq!(a.world.hammers_back[0].0, "Connor");
    assert_eq!(a.world.anims[1].character.as_ref().unwrap().fight.as_ref().unwrap().stats.0[0], 15, "gob2 untouched");
}

#[test]
fn the_hammer_turns_back_at_its_range_and_at_the_ground() {
    // Rules 7, 9: nothing in the way: out past 15,000, then back to its
    // start point.
    let mut a = fighter();
    a.world.connor_at = Some([0.0, 1_000_000.0, 100.0]);
    a.world.launch_bolt("Connor", "prhammer.kq", &prhammer(), [0.0, 0.0, 1300.0], [0.0, -5000.0, 1300.0], 10, "test");
    let mut updates = 0;
    while !a.world.bolts.is_empty() && updates < 40 {
        fly(&mut a);
        updates += 1;
    }
    let log = a.world.fight_log.join("\n");
    // azriel-hammer.md rule 9's worked example (Q148 a): turns at
    // 14,400, range back 14,400, caught after 20 updates (1.33 s).
    assert!(log.contains("hammer1: turns back (more than its range 15000) at (0, -14400, 1300), its place at the start of the update; 14400 flown out, range back 14400"), "{log}");
    assert!(log.contains("hammer1: the way back ends (more than its range 14400): removed; Connor is told it came back, 20 updates after the throw"), "{log}");
    // 14,400 back is reached at update 19; it ends on passing it.
    assert_eq!(updates, 20, "never reaches him: caught anyway");
    // At the ground near him: back at once.
    a.world.hammers_back.clear();
    a.world.launch_bolt("Connor", "prhammer.kq", &prhammer(), [0.0, 0.0, 600.0], [0.0, -700.0, 0.0], 10, "test");
    fly(&mut a);
    fly(&mut a);
    let log = a.world.fight_log.join("\n");
    assert!(log.contains("hammer2: turns back (at or below the floor grid (100)) at (0, 0, 600)"), "{log}");
    assert_eq!(a.world.hammers_back.len(), 1, "{log}");
    // Connor on its line: ignored on the way out, he stops it on the way back.
    a.world.hammers_back.clear();
    a.world.connor_at = Some([0.0, -8000.0, 100.0]);
    a.world.launch_bolt("Connor", "prhammer.kq", &prhammer(), [0.0, 0.0, 1300.0], [0.0, -5000.0, 1300.0], 10, "test");
    for _ in 0..20 {
        fly(&mut a);
    }
    let log = a.world.fight_log.join("\n");
    assert!(log.contains("hammer3 update 5 (out): at (") && !log.contains("hammer3 update 5 (out): touches"), "{log}");
    assert!(log.contains("(back): touches Connor at") && log.contains("hammer3: the way back ends (touching Connor)"), "{log}");
    assert_eq!(a.world.hammers_back.len(), 1);
}

#[test]
fn the_hammer_on_the_lever_runs_its_script_and_spares_immune_ones() {
    // Rule 8: `tmblrcyl` (type 0x461) runs lever1's script; an object
    // with bit 0x4000 takes 0 and gets no ProjImmune.
    let mut a = fighter();
    a.world.connor_at = None;
    let obj = |name: &str, t: u32| crate::collide::BoxCollider {
        name: name.into(),
        min: [-300.0, -300.0, 0.0],
        max: [300.0, 300.0, 2000.0],
        placement: Placement::at([0.0, -4000.0, 100.0]),
        kind: crate::collide::ColliderKind { collision_type: t, ..Default::default() },
    };
    a.world.launch_bolt("Connor", "prhammer.kq", &prhammer(), [0.0, 0.0, 1300.0], [0.0, -5000.0, 1300.0], 10, "test");
    for _ in 0..3 {
        a.world.bolts_step(&FlatGround, &[], &[obj("tmblrcyl", 0x461)]);
    }
    assert_eq!(a.world.hammer_calls, vec!["lever1".to_string()]);
    assert!(a.world.fight_log.join("\n").contains("object tmblrcyl at") && a.world.fight_log.join("\n").contains("no damage; lever1's script runs with lever1 ConnorAction"));
    a.world.hammer_calls.clear();
    a.world.bolts.clear();
    a.world.launch_bolt("Connor", "prhammer.kq", &prhammer(), [0.0, 0.0, 1300.0], [0.0, -5000.0, 1300.0], 10, "test");
    for _ in 0..3 {
        a.world.bolts_step(&FlatGround, &[], &[obj("statue", 0x4001)]);
    }
    let log = a.world.fight_log.join("\n");
    assert!(log.contains("object statue at") && log.contains("a hit of 0, no ProjImmune"), "{log}");
    assert!(a.world.immune_calls.is_empty() && a.world.hammer_calls.is_empty());
}

/// `PRweeper.kq` (`KQWeepBolt`, U-11) with `weepbolt.kqs`'s `BOUNDS.KQ` box (data).
fn prweeper() -> kq8_data::characters::ProjectileKeys {
    let mut p = kq8_data::characters::ProjectileKeys::from_section(
        &kq8_data::kq_text::parse(
            b"[WeeperBolt]\nclassType=KQWeepBolt\ncolliderMask=13\nshapeName=weepbolt.kqs\nvelocity=8000\nmaxDistance=10000\nduration=3\nsuckFile=lifesuck.kq\nsuckEnd=lifesuk2.kq\nsuckSound=lifesuck.wav\nmeshName=flsh\nmustReact=1\nfireAnim=suck\nhurtAnim=magicReact\ndoneAnim=suckstop\nshootOffset=1400\nhitOffset=1000\n",
        )[0],
    )
    .unwrap();
    p.bounds = Some(([-40.0, 0.0, 0.0], [40.0, 240.0, 50.0]));
    p
}

fn setup_weeper_world(connor_health: i64, connor_protection: i64) -> Active {
    let mut a = fighter();
    let o = &mut a.world.anims[0];
    o.player.movements.push(crate::named_anim::tests::movement("suck", 0.0, 1.0, false, true, vec![]));
    o.player.movements.push(crate::named_anim::tests::movement("suckstop", 0.0, 1.0, false, false, vec![]));
    o.player.start("attack");
    o.player.phase = 0.6;
    let c = o.character.as_mut().unwrap();
    c.ai.as_mut().unwrap().alarmed = true;
    let f = c.fight.as_mut().unwrap();
    f.settings.ranged_weapon = Some("INVITEM_WeeperEyes".into());
    f.settings.projectile = Some("prweeper.kq".into());
    f.settings.shoot_offsets = vec![("INVITEM_All".into(), [0.0, 0.0, 1500.0])];
    a.world.projectiles.insert("prweeper.kq".into(), prweeper());
    let suck1 = crate::named_anim::tests::still_then_open("lifesuck");
    let suck2 = crate::named_anim::tests::still_then_open("lifesuc2");
    a.world.set_templates([
        ("lifesuck.kq".to_string(), Template { name: "lifesuck".into(), script: None, placement: Placement::at([0.0; 3]), kind: TemplateKind::Anim { player: Box::new(suck1), click: None }, dithered: 0, class: "KQAnimObject".into() }),
        ("lifesuk2.kq".to_string(), Template { name: "lifesuc2".into(), script: None, placement: Placement::at([0.0; 3]), kind: TemplateKind::Anim { player: Box::new(suck2), click: None }, dithered: 0, class: "KQAnimObject".into() }),
    ]);
    a.world.connor_at = Some([0.0, -2500.0, 100.0]);
    a.set_connor_stats(ConnorStats { stats: Stats([connor_health, 10, 5, connor_protection, 0]), level: 3 });
    a
}

#[test]
fn weep_bolt_drains_connor_bypasses_protection_and_ends_cleanly() {
    // ranged-weapons.md 9 (U-11, Q194): invisible collider, shootOffsets fallback,
    // Special check, chain pieces, loop sound, 11 plain damage over 3s, release to Wait.
    let mut a = setup_weeper_world(20, 100);
    a.world.character_do(0);
    assert_eq!(a.world.bolts.len(), 1);
    assert!(a.world.bolts[0].shape.is_none(), "KQWeepBolt is never drawn");
    assert_eq!(a.world.bolts[0].position, [0.0, 0.0, 1600.0], "used INVITEM_All shootOffsets (0, 0, 1500)");

    // Fly until the bolt hits Connor (~4 updates over ~2500 units at 8000/15 per update).
    while !a.world.bolts.is_empty() {
        a.world.updates += 1;
        a.world.bolts_step(&FlatGround, &[], &[]);
    }
    assert_eq!(a.world.weep_drains.len(), 1);
    let pieces = a.world.weep_drains[0].pieces.clone();
    assert_eq!(pieces.len(), crate::fight::weep_chain_count((2500f32 * 2500.0 + 400.0 * 400.0).sqrt()));
    assert_eq!(pieces.len(), 8);
    assert!(matches!(a.world.loop_sounds.as_slice(), [crate::sound::LoopOrder::Start { start, .. }] if start.name == "lifesuck.wav" && start.looping));
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorSpecial { items, hold: true, .. } if items == "magicReact")));
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::Spawn { file, name, .. } if file == "lifesuck.kq" && name == &pieces[0])));
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::Spawn { file, name, .. } if file == "lifesuk2.kq" && name == pieces.last().unwrap())));
    let shooter_char = a.world.anims[0].character.as_deref().unwrap();
    assert_eq!(shooter_char.state, crate::character::State::Special);
    assert!(shooter_char.special_hold);
    assert_eq!(a.world.anims[0].player.movement_name(), "suck");

    // Second bolt while Connor is already in Special / being drained vanishes cleanly.
    a.world.requests.clear();
    a.world.loop_sounds.clear();
    a.world.connor_state = Some(crate::character::state_number::SPECIAL);
    a.world.launch_bolt("gob", "prweeper.kq", &prweeper(), [0.0, 0.0, 1600.0], [0.0, -2500.0, 1075.0], 0, "second");
    for _ in 0..8 {
        if a.world.bolts.is_empty() {
            break;
        }
        a.world.updates += 1;
        a.world.bolts_step(&FlatGround, &[], &[]);
    }
    assert!(a.world.bolts.is_empty());
    assert_eq!(a.world.weep_drains.len(), 1, "no second drain while target is in Special");
    assert!(a.world.loop_sounds.is_empty());

    // Advance the rest of the 3.0s duration (~45 total drain updates).
    let mut safety = 0;
    while !a.world.weep_drains.is_empty() && safety < 60 {
        a.world.updates += 1;
        a.world.bolts_step(&FlatGround, &[], &[]);
        safety += 1;
    }
    assert!(a.world.weep_drains.is_empty());
    // 11 ticks (updates 4, 8, ..., 44): protection=100 bypassed, no flinch/ouch requests.
    assert_eq!(a.world.connor_stats.unwrap().stats.0[0], 9);
    assert!(!a.world.requests.iter().any(|r| matches!(r, Request::ConnorHurt { .. })));
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorWait { .. })));
    assert!(matches!(a.world.loop_sounds.as_slice(), [crate::sound::LoopOrder::Stop { .. }]));
    for p in &pieces {
        assert!(a.world.deleted.contains(&p.to_ascii_lowercase()), "chain piece {p} should be deleted");
    }
    let shooter_char = a.world.anims[0].character.as_deref().unwrap();
    assert_eq!((shooter_char.state, shooter_char.special_hold), (crate::character::State::Special, false));
    assert_eq!(a.world.anims[0].player.movement_name(), "suckstop");
    let expected_next = a.world.now() + f64::from(shooter_char.fight.as_ref().unwrap().settings.attack_delay);
    assert!((shooter_char.fight.as_ref().unwrap().attack_time - expected_next).abs() < 1e-6);
}

#[test]
fn weep_drain_ends_when_shooter_dies_and_kills_connor_below_zero() {
    // Subcase A: shooter dies mid-drain -> chain, loop sound, ConnorWait end cleanly.
    let mut a = setup_weeper_world(20, 0);
    a.world.character_do(0);
    while !a.world.bolts.is_empty() {
        a.world.updates += 1;
        a.world.bolts_step(&FlatGround, &[], &[]);
    }
    assert_eq!(a.world.weep_drains.len(), 1);
    let pieces = a.world.weep_drains[0].pieces.clone();
    a.world.requests.clear();
    a.world.loop_sounds.clear();
    a.world.character_dies(0, crate::fight::HitKind::Normal, false);
    a.world.updates += 1;
    a.world.bolts_step(&FlatGround, &[], &[]);
    assert!(a.world.weep_drains.is_empty());
    assert!(matches!(a.world.loop_sounds.as_slice(), [crate::sound::LoopOrder::Stop { .. }]));
    assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorWait { .. })));
    for p in &pieces {
        assert!(a.world.deleted.contains(&p.to_ascii_lowercase()));
    }

    // Subcase B: drain taking Connor below 0 emits ConnorDies and not ConnorWait.
    let mut b = setup_weeper_world(2, 0);
    b.world.character_do(0);
    while !b.world.bolts.is_empty() {
        b.world.updates += 1;
        b.world.bolts_step(&FlatGround, &[], &[]);
    }
    b.world.requests.clear();
    b.world.loop_sounds.clear();
    for _ in 0..20 {
        if b.world.weep_drains.is_empty() {
            break;
        }
        b.world.updates += 1;
        b.world.bolts_step(&FlatGround, &[], &[]);
    }
    assert!(b.world.weep_drains.is_empty());
    assert!(b.world.connor_dying);
    assert_eq!(b.world.connor_stats.unwrap().stats.0[0], -1);
    assert!(b.world.requests.iter().any(|r| matches!(r, Request::ConnorDies { .. })));
    assert!(!b.world.requests.iter().any(|r| matches!(r, Request::ConnorWait { .. })), "dead Connor must not return to Wait");
    assert!(matches!(b.world.loop_sounds.as_slice(), [crate::sound::LoopOrder::Stop { .. }]));
    assert_eq!(b.world.anims[0].player.movement_name(), "suckstop");
}

#[test]
fn a_bolt_flies_straight_and_hits_the_first_character() {
    // ranged-weapons.md rules 26-30 (M5 5f-1).
    let mut a = fighter();
    a.world.anims[0].character.as_mut().unwrap().collision_type = 0x42;
    a.world.characters_solid.insert("gob".into());
    a.world.connor_at = Some([0.0, 50_000.0, 100.0]);
    // From 5,000 south of gob (at 0, 0, 100) at 1,000 up, aimed level at it.
    a.world.launch_bolt("shooter", "prscbolt.kq", &scbolt(), [0.0, -5000.0, 1000.0], [0.0, 0.0, 1000.0], 5, "test");
    let b = a.world.bolts[0].clone();
    assert!((b.heading - std::f32::consts::PI).abs() < 1e-4 && b.pitch.abs() < 1e-6, "{b:?}");
    let balls = b.balls.clone().unwrap();
    assert_eq!((balls.radius, balls.heights.clone()), (235.0, vec![235.0]), "one ball of 235 (Q140 a)");
    fly(&mut a);
    let y = a.world.bolts[0].position[1];
    assert!((y + 5000.0 - 8000.0 / 15.0).abs() < 0.1, "533 per update: {y}");
    for _ in 0..10 {
        fly(&mut a);
    }
    assert!(a.world.bolts.is_empty());
    let log = a.world.fight_log.join("\n");
    // Gob's cylinder: radius 800 (+235), so the ball touches it at y −1,035.
    assert!(log.contains("bolt1 update 8: touches gob at (") && log.contains(", -1035, 1000), 3965 travelled") && log.contains("a hit of 5, Projectile"), "{log}");
    assert!(log.contains("gob: hit by shooter, Projectile"), "{log}");
    // Pitched: aimed 1,000 down over 5,000, asin(1000 / 5099).
    a.world.launch_bolt("shooter", "prscbolt.kq", &scbolt(), [0.0, -5000.0, 2000.0], [0.0, 0.0, 1000.0], 5, "test");
    let p = a.world.bolts[0].pitch.to_degrees();
    assert!((p + 11.31).abs() < 0.01, "{p}");
}

#[test]
fn a_bolt_ends_at_the_floor_grid_or_its_range_and_spares_its_shooter() {
    let mut a = fighter();
    a.world.anims[0].character.as_mut().unwrap().collision_type = 0x42;
    a.world.characters_solid.insert("gob".into());
    a.world.connor_at = None;
    // Shot by gob itself from inside its own cylinder: not hit (rule 29);
    // level at 1,000 up, away from anything: gone after 34 updates (18,133 > 18,000).
    a.world.launch_bolt("gob", "prscbolt.kq", &scbolt(), [0.0, 0.0, 1000.0], [0.0, -5000.0, 1000.0], 5, "test");
    for _ in 0..33 {
        fly(&mut a);
    }
    assert_eq!(a.world.bolts.len(), 1);
    fly(&mut a);
    assert!(a.world.bolts.is_empty());
    let log = a.world.fight_log.join("\n");
    assert!(log.contains("bolt1 update 34: at (0, -18133, 1000), 18133 travelled; more than its range 18000: removed"), "{log}");
    // Aimed down at the ground: removed below the floor grid (100).
    a.world.launch_bolt("shooter", "prscbolt.kq", &scbolt(), [0.0, -20_000.0, 600.0], [0.0, -19_000.0, 0.0], 5, "test");
    fly(&mut a);
    fly(&mut a);
    assert!(a.world.bolts.is_empty());
    assert!(a.world.fight_log.join("\n").contains("at or below the floor grid (100): removed, no damage"));
}

#[test]
fn a_character_s_bolt_starts_at_its_arrow_part_found_once() {
    // ranged-weapons.md rule 24 (M5 5f-2): spbattck's `arrow` at its
    // `do` frame, about (−55, −1,367, 954); gob faces −y (heading 0).
    let mut a = fighter();
    {
        let o = &mut a.world.anims[0];
        let attack = o.player.movements.iter_mut().find(|m| m.name == "attack").unwrap();
        attack.frame_parts = (0..16).map(|k| if k == 9 { vec![("arrow".to_string(), kq8_data::shape::Transform { flags: 0, m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], p: [-55.0, -1367.0, 954.0] })] } else { vec![] }).collect();
        o.player.start("attack");
        // The update that passed its `do` cue (0.5, frame 8) ends at
        // 0.6: frame 9, shown now, counts (Q140 c).
        o.player.phase = 0.6;
        let c = o.character.as_mut().unwrap();
        let f = c.fight.as_mut().unwrap();
        f.settings.ranged_weapon = Some("INVITEM_SmCrossbow".into());
        f.settings.projectile = Some("Prscbolt.kq".into());
        c.ai.as_mut().unwrap().alarmed = true;
    }
    a.world.projectiles.insert("prscbolt.kq".into(), scbolt());
    a.world.connor_at = Some([0.0, -8000.0, 100.0]);
    a.world.character_do(0);
    let b = a.world.bolts[0].clone();
    assert_eq!(b.position.map(f32::round), [-55.0, -1367.0, 1054.0], "gob at (0, 0, 100) + the part");
    let log = a.world.fight_log.join("\n");
    assert!(log.contains("start offset (-55, -1367, 954): its part 'arrow' in frame 9 of 'attack' (kept from now on)"), "{log}");
    // Kept: a later shot from another frame starts at the same offset.
    a.world.anims[0].player.phase = 0.0;
    a.world.character_do(0);
    assert!(a.world.fight_log.join("\n").contains("start offset (-55, -1367, 954): kept from an earlier shot"));
}

#[test]
fn connor_s_bolt_starts_at_the_crossbow_part_and_flies_to_the_aim_point() {
    // ranged-weapons.md rules 17, 21-25 (M5 5f-4, 5f-5).
    let mut a = fighter();
    a.world.anims[0].character.as_mut().unwrap().collision_type = 0x42;
    a.world.characters_solid.insert("gob".into());
    a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 5, 0, 0]), level: 1 });
    a.world.projectiles.insert("prscbolt.kq".into(), scbolt());
    a.world.connor_projectile = Some("Prscbolt.kq".into());
    a.world.connor_shoot_offset = [-315.0, -327.0, 1027.0];
    // Connor 5,000 south of gob, facing it (heading pi: +y).
    let r = kq8_data::objects::rotation([0.0, 0.0, std::f32::consts::PI]);
    a.world.connor_shoot([0.0, -5000.0, 100.0], r, Some(([-231.0, -832.0, 1067.0], "test part".into())), [0.0, 0.0, 1167.0], "attack");
    let b = a.world.bolts[0].clone();
    assert_eq!(b.position.map(f32::round), [231.0, -4168.0, 1167.0], "832 ahead, 231 to his right, 1,067 up");
    assert_eq!((b.damage, b.shooter.as_str()), (5, "Connor"));
    assert_eq!(a.world.connor_shoot_offset, [-231.0, -832.0, 1067.0], "kept as his shoot offset");
    for _ in 0..10 {
        fly(&mut a);
    }
    assert!(a.world.fight_log.join("\n").contains("gob: hit by Connor, Projectile"));
    // No part in the frame: his shoot offset; NoRanged: no bolt.
    a.world.connor_shoot([0.0, -5000.0, 100.0], r, None, [0.0, 0.0, 1167.0], "attack");
    assert!(a.world.fight_log.join("\n").contains("start offset (-231, -832, 1067): no such part in the frame: his shoot offset"));
    a.world.connor_projectile = None;
    a.world.connor_shoot([0.0, -5000.0, 100.0], r, None, [0.0, 0.0, 1167.0], "attack");
    assert!(a.world.fight_log.join("\n").contains("he has no bolt file (NoRanged): no shot"));
}

#[test]
fn a_bolt_on_an_immune_character_does_no_damage_and_tells_its_script() {
    // Rule 30: type bit 0x4000 (the Wizard and the Knight, 0xC021).
    let mut a = fighter();
    a.world.anims[0].character.as_mut().unwrap().collision_type = 0xC021;
    a.world.characters_solid.insert("gob".into());
    a.world.connor_at = None;
    a.world.launch_bolt("shooter", "prscbolt.kq", &scbolt(), [0.0, -3000.0, 1000.0], [0.0, 0.0, 1000.0], 5, "test");
    for _ in 0..6 {
        fly(&mut a);
    }
    let log = a.world.fight_log.join("\n");
    assert!(log.contains("has the immune bit 0x4000: a hit of 0, its script gets ProjImmune"), "{log}");
    assert_eq!(a.world.anims[0].character.as_ref().unwrap().fight.as_ref().unwrap().stats.0[0], 15);
    assert_eq!(a.world.immune_calls, vec!["gob".to_string()]);
}

#[test]
fn connor_s_hit_on_a_scripted_object_kills_it_below_0() {
    // M5 5c fix 5: doors.md rules 19-20, anim-scripts.md rule 19 (all 0
    // without a stats= line); a barrel's type 0x141 (not clickable).
    let script = "if test $2 == Die\n set B::died $1 $3\nendif\n";
    let mut barrel = Clickable::plain("barrel.07", "KQObject", [-300.0, -310.0, 0.0], [300.0, 310.0, 680.0], Placement::at([0.0, 0.0, 100.0]), 0x141);
    barrel.script = Some("barelup.cs".into());
    let mut a = Active::new(Vars::default(), vec![], vec![barrel], ["Connor".to_string()], [("barelup.cs".to_string(), script.as_bytes().to_vec())]);
    a.start();
    a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
    assert_eq!(a.pick_attack([0.0, -5000.0, 400.0], [0.0, 1.0, 0.0]).map(|(n, _)| n).as_deref(), Some("barrel.07"));
    assert!(a.pick([0.0, -5000.0, 400.0], [0.0, 1.0, 0.0]).is_none(), "the plain click doesn't pick it");
    a.world.connor_do([0.0, -1500.0, 100.0], std::f32::consts::PI, 2350.0, Some("barrel.07"), false, "attack");
    let log = a.world.fight_log.join("\n");
    assert!(log.contains("hits object barrel.07") && log.contains("health 0 -> -") && log.contains("Die Normal"), "{log}");
    a.update();
    assert_eq!(a.scripts.vars.get("B::died"), Some("barrel.07 Normal"));
}

#[test]
fn connor_s_hit_on_a_door_runs_die_below_0() {
    // doors.md rules 18-20 (Daventry's Tombdor2, stats=1 0 0 0 0): the
    // swing's target is the door (ranged-weapons.md rule 32); a door
    // without a stats= line keeps its 10,000.
    let script = "if test $2 == Die\n set D::died $1 $3\nendif\n";
    let mut a = super::tests::active(script, &[]);
    a.start();
    a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
    a.set_stats("Condoor", Stats([crate::stats::DOOR_HEALTH, 0, 0, 0, 0]));
    a.world.connor_do([0.0, -1500.0, 0.0], std::f32::consts::PI, 2350.0, Some("Condoor"), false, "attack");
    a.update();
    let log = a.world.fight_log.join("\n");
    assert!(log.contains("hits object Condoor") && !log.contains("Die Normal"), "{log}");
    assert_eq!(a.scripts.vars.get("D::died"), None, "10,000 health: still above 0");
    a.set_stats("Condoor", Stats([1, 0, 0, 0, 0]));
    a.world.connor_do([0.0, -1500.0, 0.0], std::f32::consts::PI, 2350.0, Some("Condoor"), false, "attack");
    a.update();
    assert_eq!(a.scripts.vars.get("D::died"), Some("Condoor Normal"));
}

#[test]
fn a_scripted_clickable_eats_itself_once() {
    let mut a = with_clickables(Some("fish.cs"));
    assert_eq!(a.scripts.vars.get("F::init"), Some("fishies.01"), "Init (Q64 c stand-in)");
    let near = [0.0, -1000.0, 0.0];
    let r = a.click("fishies.01", near, 2350.0, None);
    assert_eq!(r, ClickResult::Script(["fishies.01", "ConnorAction", "do", "do"].map(String::from).to_vec()));
    assert!(a.world.clickables[0].gone);
    // It still turns Connor: the removal waits for the end of the
    // event (clicking.md rule 22; our reading, Q105).
    assert!(matches!(&a.world.requests[..], [Request::Delete { name, .. }, Request::ClickTurn { name: t, .. }] if name == "fishies.01" && t == "fishies.01"));
    let log = a.take_log().join("\n");
    assert!(log.contains("KQSound::play eat.aud: plain sound started"), "{log}");
    assert!(matches!(&a.world.sounds[..], [s] if s.name == "eat.aud" && s.placed.is_none() && !s.looping && s.group == 0));
    assert!(log.contains("deleteObject fishies.01: clickable object deleted"), "{log}");
    // Gone: not picked, a click does nothing, its cue (1 s later) is dropped.
    assert_eq!(a.pick([0.0, -5000.0, 100.0], [0.0, 1.0, 0.0]), None);
    assert_eq!(a.click("fishies.01", near, 2350.0, None), ClickResult::Nothing);
    for _ in 0..20 {
        a.update();
    }
    let log = a.take_log().join("\n");
    assert!(log.contains("KQStatsChangeRequestEvent 2 0 0 0 0 to Connor") && log.contains("Connor's stats unknown"), "{log}");
    assert!(log.contains("event KQCueEvent 1 0 to fishies.01 (sent by fish.cs line 7): deleted; dropped"), "{log}");
}

#[test]
fn a_click_call_asks_for_a_turn_to_the_object_after_the_script() {
    // clicking.md rules 25-29: after the ConnorAction call, a turn to
    // the object's placement point; not with doNotPointAt; not for a
    // stock remark.
    let mut a = with_object("set Clicked $3
", "x");
    a.world.requests.clear();
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    assert!(matches!(&a.world.requests[..], [Request::ClickTurn { name, target, at }] if name == "basket1" && *target == [0.0, 0.0] && at.contains("(do)")));
    let log = a.take_log().join("
");
    assert!(log.contains("click basket1: call do: turn to basket1 at (0, 0) asked for"), "{log}");
    a.world.requests.clear();
    a.world.objects[0].do_not_point_at = true;
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    assert!(a.world.requests.is_empty());
    assert!(a.take_log().join("
").contains("call do: doNotPointAt: no turn (rule 29)"));
    // Out of reach, tooFarAwayAction 0: the stock remark, no call.
    a.world.objects[0].do_not_point_at = false;
    assert_eq!(a.click("basket1", [0.0, -90000.0, 0.0], 2350.0, None), ClickResult::TooFar);
    assert!(a.world.requests.is_empty());
    assert!(a.take_log().join("
").contains("no call: no turn (clicking.md rule 26)"));
    // tooFarAwayAction 1: the TooFar call turns him from any distance.
    a.world.objects[0].too_far_away_action = 1;
    a.click("basket1", [0.0, -90000.0, 0.0], 2350.0, None);
    assert!(matches!(&a.world.requests[..], [Request::ClickTurn { at, .. }] if at.contains("(TooFar)")));
}

#[test]
fn a_picked_up_item_does_not_turn_him_by_default() {
    // clicking.md rule 29: items default to doNotPointAt 1.
    let mut a = with_items(MAKE);
    a.world.requests.clear();
    a.click("NoName0", [1000.0, -3000.0, 500.0], 2350.0, None);
    assert!(!a.world.requests.iter().any(|r| matches!(r, Request::ClickTurn { .. })));
    assert!(a.take_log().join("
").contains("click NoName0: call do: doNotPointAt: no turn (rule 29)"));
}

#[test]
fn a_clickable_without_a_script_is_only_logged() {
    let mut a = with_clickables(None);
    assert_eq!(a.click("fishies.01", [0.0, -1000.0, 0.0], 2350.0, None), ClickResult::NotADoor);
    assert!(a.world.requests.is_empty());
}

#[test]
fn delete_object_on_a_scripted_object_and_on_other_objects() {
    let script = "if test $2 == ConnorAction\n deleteObject $1\n deleteObject keepwall\n set R1 $Console::Return\n deleteObject nothere\n set R2 $Console::Return\nendif\n";
    let mut a = with_object(script, "x");
    a.world.known.insert("keepwall".into());
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    assert!(a.world.objects[0].gone && a.world.objects[0].hidden);
    assert_eq!(a.pick([0.0, -5000.0, 200.0], [0.0, 1.0, 0.0]), None);
    // Any placed object (here `keepwall`) is deleted too: the viewer hides it.
    assert_eq!(a.world.requests.len(), 3, "{}", a.world.log.join("
"));
    assert_eq!((a.scripts.vars.get("R1"), a.scripts.vars.get("R2")), (Some("0"), Some("1")));
    let log = a.take_log().join("\n");
    assert!(log.contains("deleteObject keepwall: placed object deleted") && log.contains("deleteObject: Object \"nothere\" doesn't exist"), "{log}");
}

#[test]
fn delete_object_on_doors_and_chests_and_several_names() {
    let mut a = with_chest(Some("Crystal"));
    let door = active(PLAIN, &[]).world.doors.remove(0);
    a.world.known.insert(door.door.name.to_ascii_lowercase());
    a.world.doors.push(door);
    a.world.sources.insert("d.cs".into(), b"deleteObject Condoor smlchst3\n".to_vec());
    a.scripts.call("d.cs", &[], &mut a.world);
    assert!(a.world.doors[0].gone && a.world.doors[0].collider().is_none());
    assert!(a.world.chests[0].gone && a.world.chests[0].collider().is_none());
    assert_eq!(a.pick([0.0, -5000.0, 400.0], [0.0, 1.0, 0.0]), None);
    assert_eq!(a.click("Condoor", NEAR, 2350.0, None), ClickResult::Nothing);
    assert_eq!(a.world.requests.len(), 2);
    // Deleting again: no such object any more.
    a.scripts.call("d.cs", &[], &mut a.world);
    assert_eq!(a.scripts.vars.get(crate::script::RETURN), Some("1"));
}

#[test]
fn what_an_end_loop_script_sends_with_delay_0_happens_before_drawing() {
    // anim-scripts.md rule 8 (Q119): the Uglybeast's `pivot` → `stand`.
    let script = "if test $2 == ConnorAction\n sendEvent 0 $1 KQAnimPlayEvent open\nelse if test $2 == EndLoop\n sendEvent 0 $1 KQAnimPlayEvent stop\nendif\nendif\n";
    let mut a = with_object(script, "x");
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    let mut n = 0;
    while a.world.objects[0].player.movement_name() != "open" && n < 5 {
        a.update();
        n += 1;
    }
    // Until `open` has played: then, in the update it ends, `stop` is
    // already the movement (never a frame of `open`'s end left over).
    while a.world.objects[0].player.movement_name() == "open" && n < 40 {
        a.update();
        n += 1;
    }
    assert_eq!(a.world.objects[0].player.movement_name(), "stop");
    let log = a.take_log().join("\n");
    assert!(log.contains("handled before drawing"), "{log}");
    let ended = log.lines().find(|l| l.contains("movement 'open' finished")).map(|l| l.split(':').next().unwrap().to_string());
    let stopped = log.lines().find(|l| l.contains("KQAnimPlayEvent stop to")).map(|l| l.split(':').next().unwrap().to_string());
    assert_eq!(ended, stopped, "the same update: {log}");
}

#[test]
fn a_basket_gives_once_and_opens() {
    let mut a = with_object(BASKET, "B::full");
    assert_eq!(a.scripts.vars.get("B::init"), Some("basket1"), "Init at the start (Q64 stand-in)");
    let near = [0.0, -1000.0, 0.0];
    let r = a.click("basket1", near, 2350.0, None);
    assert_eq!(r, ClickResult::Script(["basket1", "ConnorAction", "do", "do"].map(String::from).to_vec()));
    assert_eq!(a.world.items.count("Connor", "INVITEM_Crystal"), 5);
    // The event is handled in the next update, which starts `open`.
    a.update();
    assert_eq!(a.world.objects[0].player.movement_name(), "open");
    for _ in 0..14 {
        a.update();
    }
    assert_eq!(a.scripts.vars.get("B::ended"), None, "open still playing");
    a.update();
    assert_eq!(a.scripts.vars.get("B::ended"), Some("open"), "EndLoop open (clicking.md rule 21)");
    // Second click: empty now, nothing more given.
    a.click("basket1", near, 2350.0, None);
    assert_eq!(a.world.items.count("Connor", "INVITEM_Crystal"), 5);
    // Too far; an item in hand that it doesn't accept.
    assert_eq!(a.click("basket1", [0.0, -6000.0, 0.0], 2350.0, None), ClickResult::TooFar);
    let bread = Item { object: "bread.1".into(), kind: "INVITEM_Bread".into() };
    assert_eq!(a.click("basket1", near, 2350.0, Some(&bread)), ClickResult::Refused);
    // The pick ray finds it.
    assert_eq!(a.pick([0.0, -5000.0, 200.0], [0.0, 1.0, 0.0]).map(|(n, _)| n), Some("basket1".to_string()));
}

#[test]
fn a_small_chest_puts_coins_beside_itself_then_says_empty() {
    let mut a = with_object(SMALL_CHEST, "S::full");
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    let coins = a.world.items.get("NoName0").unwrap().clone();
    assert_eq!((coins.quantity, coins.place, coins.script.as_deref()), (35, Place::World { position: [300.0, 0.0, 0.0], angles: [0.0, 0.0, 1.57] }, Some("coin.cs")));
    a.update();
    assert_eq!(a.world.objects[0].player.movement_name(), "open");
    a.take_log();
    a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    let log = a.take_log().join("\n");
    assert!(log.contains("KQMonster::speak Connor to Connor: 0 109 14 33 1…1: to itself, no turn; ConnorTalk: queued"), "{log}");
    // A movement it doesn't have: movement 0 under that name
    // (anim-scripts.md rule 5), logged.
    let mut b = with_object("sendEvent 0 $1 KQAnimPlayEvent fly\n", "x");
    b.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
    b.update();
    let log = b.take_log().join("\n");
    assert!(log.contains("starts at once: 'fly' (unknown name: movement 0 'stop' plays)"), "{log}");
    assert_eq!((b.world.objects[0].player.current, b.world.objects[0].player.movement_name()), (0, "fly"));
}

#[test]
fn walk_and_run_zones_ask_for_the_run_switch_and_the_camera_range() {
    let mut a = with_trap("if test $2 == On\n KQConner::setRun 0\n KQCamera::setRange 1000 2500\n KQMusic::push minside.aud\nelse if test $2 == Off\n KQCamera::setRange 3000 3000\nendif\nendif\n");
    connor_at(&mut a, 0.0);
    let r = std::mem::take(&mut a.world.requests);
    assert!(matches!(&r[..], [Request::SetRun { run: false, .. }, Request::SetRange { min, max, .. }] if *min == 1000.0 && *max == 2500.0), "{r:?}");
    assert!(a.take_trap_log().join("\n").contains("KQMusic::push minside.aud: due at"));
    // Refused: min not below max; nothing asked.
    connor_at(&mut a, 5000.0);
    assert!(a.world.requests.is_empty());
    assert_eq!(a.scripts.vars.get(crate::script::RETURN), Some("1"));
}

#[test]
fn music_push_and_pop_act_02_s_later_in_order_play_at_once() {
    // sound.md rule 57f, the church trap's pattern (not a copy).
    let mut a = with_trap("if test $2 == On\n KQMusic::push mchurch.aud\n KQMusic::pop mbattle.aud\n KQMusic::play mwizard.aud\nelse if test $2 == Off\n KQMusic::push\n KQMusic::create x\nendif\nendif\n");
    connor_at(&mut a, 0.0);
    assert_eq!(a.world.music, [MusicRequest::Play("mwizard.aud".into())], "play: at once");
    a.world.music.clear();
    // Sent at game time 0; each update handles what is due at its
    // start (0, 1/15, 2/15, 3/15 s).
    for _ in 0..3 {
        a.update();
    }
    assert!(a.world.music.is_empty(), "not before 0.2 s");
    a.update();
    assert_eq!(a.world.music, [MusicRequest::Push("mchurch.aud".into()), MusicRequest::Pop("mbattle.aud".into())], "at 0.2 s, in order");
    connor_at(&mut a, 5000.0);
    let log = a.take_trap_log().join("\n");
    assert!(log.contains("Usage: KQMusic::push music_file"), "{log}");
    assert!(log.contains("KQMusic::create is obsolete, use music.kq instead"), "{log}");
}

#[test]
fn connor_gravity_command_emits_request() {
    let mut a = with_trap("if test $2 == On\n KQObject::setUseGravity Connor 0\n KQObject::setUseGravity Connor 1\n KQMonster::setMonUseGravity Connor 0\nendif\n");
    connor_at(&mut a, 0.0);
    let got: Vec<bool> = a
        .world
        .requests
        .iter()
        .filter_map(|r| match r {
            Request::ConnorGravity { on, .. } => Some(*on),
            _ => None,
        })
        .collect();
    assert_eq!(got, vec![false, true, false], "{:?}", a.world.requests);
}

#[test]
fn move_clears_character_walk_step() {
    let mut a = with_trap("if test $2 == On\n move Dragon 0 1000 2000 300 0 0 0\nendif\n");
    let mut ch = crate::character::Character::new(false, 0x20, 0.0, false, false, true, 1);
    ch.walk.step = [-256.0, 280.0, 0.0];
    let mv = crate::door::DoorMovement {
        name: "stop".into(),
        shape: String::new(),
        start: 0.0,
        speed: 1.0,
        repeat: true,
        cut_short: true,
        play_time: 1.0,
        frame_steps: vec![crate::door::identity()],
        first_in_file: true,
        frame_parts: Vec::new(),
        cues: Vec::new(),
        transitions: Vec::new(),
    };
    let player = crate::named_anim::NamedAnimPlayer::new("Dragon", vec![mv], 0, Placement::at([0.0; 3]));
    a.world.anims.push(AnimObject {
        player,
        script: None,
        gone: false,
        character: Some(Box::new(ch)),
        translucency: None,
        boulder: None,
        lava_tile: None,
        push_tile: None,
    });
    connor_at(&mut a, 0.0);
    let dragon = a.world.anims.iter().find(|o| o.player.name == "Dragon").unwrap();
    assert_eq!(dragon.player.base.position, [1000.0, 2000.0, 300.0]);
    assert_eq!(dragon.character.as_deref().unwrap().walk.step, [0.0; 3]);
}

#[test]
fn respawned_clickable_can_be_clicked_and_deleted_again() {
    let mut a = with_trap("if test $2 == On\n noop\nendif\n");
    let t = Template {
        name: "Collider".into(),
        script: Some("trap.cs".into()),
        placement: Placement::at([0.0; 3]),
        class: "KQObject".into(),
        dithered: 0,
        kind: TemplateKind::Still {
            bounds: Some(([-100.0; 3], [100.0; 3])),
            collision_type: CLICKABLE | 0x1,
            gravity: None,
        },
    };
    a.world.templates.insert("collider.kq".into(), t);
    let load = vec!["loadKQ".into(), "collider.kq".into(), "Box1".into(), "0".into(), "0".into(), "0".into(), "0".into(), "0".into(), "0".into()];
    a.world.load_kq(&load, "test1");
    assert!(a.world.delete_one("Box1", "test delete 1"));
    assert_eq!(a.world.clickables.iter().filter(|c| c.name == "Box1" && !c.gone).count(), 0);
    // Real game runs loadKQ in a later event (EndLoop cdsc13), after deleted_this_event clears.
    a.world.deleted_this_event.clear();
    // Simulate a deleted DistanceTest entity switching Box1 off mid-flight before respawn.
    assert!(a.switch_collider("Box1", false));
    a.world.load_kq(&load, "test2");
    assert!(
        !a.world.is_switched_off("Box1"),
        "respawned Box1 must clear stale switched_off state"
    );
    assert!(
        a.pick([0.0, -500.0, 0.0], [0.0, 1.0, 0.0]).is_some(),
        "respawned Box1 should be hit by pick()"
    );
    let res = a.click("Box1", [0.0; 3], 500.0, None);
    assert!(matches!(res, ClickResult::Script(_)), "respawned Box1 should be clickable: {res:?} log={:?}", a.take_log());
    assert!(a.world.delete_one("Box1", "test delete 2"));
    assert_eq!(a.world.clickables.iter().filter(|c| c.name == "Box1" && !c.gone).count(), 0);
}

#[test]
fn go_home_on_unborn_character_at_home_keeps_it_unborn_until_triggered() {
    let mut a = with_object("x\n", "x");
    let (_, mut p) = crate::character::tests::walker(1000.0, 1000.0);
    p.name = "hench05".into();
    p.base.position = [1000.0, 1000.0, 0.0];
    p.movements.push(crate::named_anim::tests::movement("birth", 0.0, 1.0, false, false, vec![]));
    let mut c = crate::character::Character::new(false, 0x10, 0.0, true, false, true, 3);
    c.unborn = true;
    c.bounds = Some(([-350.0, -350.0, 0.0], [350.0, 350.0, 1620.0]));
    c.mover = Some(Box::new(crate::connor_mover::Mover::character(
        p.base.position,
        true,
        [-350.0, -350.0, 0.0],
        [350.0, 350.0, 1620.0],
        (0x42, 0x281F),
        (325.0, 325.0),
        -1,
    )));
    let kq = kq8_data::kq_text::parse(b"[Shadmon]\nclassType=KQMonster\nanimFile=shadmon.anm\nwanders=0\n");
    let mut s = kq8_data::characters::AiSettings::from_keys(&kq8_data::characters::CharacterKeys::from_section(&kq[0]).unwrap());
    (s.alarm_radius, s.attack_dist, s.home_radius, s.chase_radius) = (8000.0, 8000.0, 0.0, 0.0);
    let mut ai = crate::character_ai::Ai::new(s, p.base.position, 1620.0, false);
    ai.has_birth = true;
    c.ai = Some(ai);
    a.add_anims([AnimObject { player: p, script: None, gone: false, character: Some(Box::new(c)), translucency: None, boulder: None, lava_tile: None, push_tile: None }]);

    // Off-range unborn character receives goHome then goHome 0 (temple1 home1.cs).
    assert_eq!(a.world.monster_ai_command(&["KQMonster::goHome".into(), "hench05".into()], "home1.cs").as_str(), "0");
    let ch = a.world.anims[0].character.as_ref().unwrap();
    assert!(ch.unborn, "must remain unborn after goHome");
    assert_eq!(ch.state, crate::character::State::None, "must not transition to Wait before first update");
    assert_eq!(a.world.monster_ai_command(&["KQMonster::goHome".into(), "hench05".into(), "0".into()], "home1.cs").as_str(), "0");

    // Moved near Connor and ticked (trap05.cs): enters Birth, then rises visibly.
    a.world.anims[0].player.base.position = [94318.0, 73774.0, 5395.0];
    a.world.anims[0].character.as_deref_mut().unwrap().ai.as_mut().unwrap().home = [94318.0, 73774.0, 5395.0];
    a.world.characters_in_range.insert("hench05".into());
    a.world.anims[0].character.as_deref_mut().unwrap().in_range = true;
    a.world.connor_at = Some([92318.0, 73774.0, 5395.0]);
    watch(&mut a, &[], 20);
    let ch = a.world.anims[0].character.as_ref().unwrap();
    assert!(!ch.unborn, "hench05 must rise once seen near Connor");
    assert_eq!(ch.state, crate::character::State::Wait);
}

#[test]
fn toss_items_works_after_delete_object_in_same_event_only() {
    // temple1 potcr.cs / potmd.cs: `deleteObject $1` followed by `KQObject::tossItems $1 0 ...`
    let script = "if test $2 == Die\n deleteObject $1\n KQObject::tossItems $1 0 Crystal,Crystal,Crystal\nendif\n";
    let mut a = with_object(script, "x");
    a.world.clickables.push(Clickable::plain(
        "pot.02".into(),
        "KQObject".into(),
        [-50.0, -50.0, 0.0],
        [50.0, 50.0, 100.0],
        Placement::at([1234.0, 5678.0, 6049.0]),
        0x41,
    ));
    a.world.known.insert("pot.02".into());
    a.scripts.call("o.cs", &["pot.02".into(), "Die".into()], &mut a.world);
    let item_log = a.world.item_log.clone();
    let log = a.take_log();
    assert_eq!(a.world.flights.len(), 3, "item_log={item_log:?} log={log:?}");
    assert!(a.world.flights.iter().all(|f| f.from == [1234.0, 5678.0, 6049.0]));

    // Once event_done() clears the same-event table, `tossItems` sees the object as gone.
    a.world.world_command(&["KQObject::tossItems".into(), "pot.02".into(), "0".into(), "Crystal".into()], "later");
    assert_eq!(a.world.flights.len(), 3);
    assert!(a.take_log().join("\n").contains("ERROR tossItems: no object 'pot.02'; nothing made"));
}

#[test]
fn connor_change_anm_file_emits_request() {
    let mut a = with_trap("if test $2 == On\n KQMonster::changeAnmFile Connor hallight.anm\n KQMonster::changeAnmFile Connor conner.anm\nendif\n");
    connor_at(&mut a, 0.0);
    let got: Vec<String> = a
        .world
        .requests
        .iter()
        .filter_map(|r| match r {
            Request::ConnorChangeAnmFile { file, .. } => Some(file.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(got, vec!["hallight.anm", "conner.anm"], "{:?}", a.world.requests);
}

#[test]
fn push_tile_with_root_motion_moves_exactly_one_slot() {
    let mut a = with_object("x\n", "x");
    let step = crate::push_tile::PUSH_TILE_STEP;
    let mut up = crate::named_anim::tests::movement("up", 0.0, 1.0, false, false, vec![]);
    up.play_time = 0.5;
    // Play-once root motion summing to exactly (0, +780, 0).
    let per_frame = step / 10.0;
    up.frame_steps = std::iter::once(crate::door::identity())
        .chain((0..10).map(|_| shape_transform_step([0.0, per_frame, 0.0])))
        .collect();
    let stop = crate::named_anim::tests::movement("stop", 0.0, 0.0, true, true, vec![]);
    let start_pos = [99_220.0, 129_970.0, 4_000.0];
    let mut player = crate::named_anim::NamedAnimPlayer::new("order03", vec![stop, up], 0, Placement::at(start_pos));
    player.loops_move_base = true;
    a.add_anims([AnimObject {
        player,
        script: None,
        gone: false,
        character: None,
        translucency: None,
        boulder: None,
        lava_tile: None,
        push_tile: Some(crate::push_tile::PushTile::new(31)),
    }]);
    assert!(a.push_call_with_normal("order03", [0.0, -1.0, 0.0]));
    for _ in 0..20 {
        a.update();
    }
    let tile = &a.world.anims[0];
    assert_eq!(tile.push_tile.unwrap().tile_pos, 21);
    assert_eq!(tile.push_tile.unwrap().target_pos, None);
    let pos = tile.player.base.position;
    assert!((pos[0] - start_pos[0]).abs() < 1e-3, "x moved: {pos:?}");
    assert!((pos[1] - (start_pos[1] + step)).abs() < 1e-3, "expected exactly +780, got {pos:?}");
    assert!((pos[2] - start_pos[2]).abs() < 1e-3, "z moved: {pos:?}");
}

fn shape_transform_step(p: [f32; 3]) -> kq8_data::shape::Transform {
    kq8_data::shape::Transform { flags: 0, m: crate::door::identity().m, p }
}

#[test]
fn protree_collision_shape_2_uses_rotated_box_collider() {
    // connor-collision.md rules 17a–17b (Q224): Swamp's Protree (KQGeometryTalker).
    let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], []);
    let mut ch = crate::character::Character::new(true, 0x10, 0.0, false, true, false, 1);
    ch.collision_type = 0xC021;
    ch.collision_mask = 0;
    ch.collision_shape = 2;
    ch.bounds = Some(([-4400.0, -640.0, 0.0], [4400.0, 4600.0, 5840.0]));
    a.add_anims([AnimObject {
        player: NamedAnimPlayer::new("Protree", vec![crate::named_anim::tests::still_then_open("Protree").movements.remove(0)], 0, Placement::at([129_535.0, 93_732.0, 6_868.0])),
        script: Some("protree.cs".into()),
        gone: false,
        character: Some(Box::new(ch)),
        translucency: None,
        boulder: None,
        lava_tile: None,
        push_tile: None,
    }]);
    a.world.characters_solid.insert("protree".into());
    a.world.update_character_colliders();

    assert!(a.world.character_colliders.is_empty(), "collisionShape=2 must not build a cylinder");
    assert_eq!(a.world.character_box_colliders.len(), 1);
    assert_eq!(a.world.character_box_colliders[0].name, "Protree");

    struct Flat(f32);
    impl crate::connor_mover::GroundLookup for Flat {
        fn ground(&self, _: f32, _: f32) -> Option<(f32, [f32; 3])> {
            Some((self.0, [0.0, 0.0, 1.0]))
        }
    }
    let ground = Flat(6_868.0);
    let mut scene = crate::connor_mover::Scene::new(&ground, &[], &[]);
    scene.characters = &a.world.character_colliders;
    scene.character_boxes = &a.world.character_box_colliders;

    use crate::connor_mover::MoverWorld;
    let balls = crate::collide::BallStack::from_box(crate::connor_mover::CONNOR_BOX.0, crate::connor_mover::CONNOR_BOX.1);
    // Conversation spot profinfo.kq (128800, 91400) is clear (old radius-4400 cylinder blocked at Y=89,132).
    assert!(
        scene.sweep(&balls, [128_800.0, 88_000.0, 6_868.0], [128_800.0, 91_400.0, 6_868.0]).is_none(),
        "path to Protree conversation spot must be clear"
    );
    // Moving north into Protree hits its south face at Y = 93732 - 640 - 200 = 92892 (pulled back 25).
    let hit = scene.sweep(&balls, [129_535.0, 91_400.0, 6_868.0], [129_535.0, 94_000.0, 6_868.0]).expect("should hit Protree south face");
    assert_eq!(hit.what, "Protree");
    assert!((hit.touch[1] - 92_892.0).abs() < 1.0, "expected touch Y ~92892, got {:?}", hit.touch);
    assert!((hit.position[1] - 92_867.0).abs() < 1.0, "expected pull-back Y ~92867, got {:?}", hit.position);
}
