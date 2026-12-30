//! Game rules for the KQ8 rewrite, without any drawing code.
//!
//! The rules come from the behaviour notes in `docs/behaviour/`; each
//! module names the note it follows. The game logic runs at a fixed
//! [`UPDATES_PER_SECOND`] (docs/DESIGN.md, M2 "Physics rate").

pub mod anim;
pub mod camera;
pub mod orbit_camera;
pub mod controls;
pub mod gamepad;
pub mod hints;
pub mod pad_help;
pub mod modern_help;
pub mod camera_flight;
pub mod caption;
pub mod character;
pub mod character_ai;
pub mod chest;
pub mod choice;
pub mod click;
pub mod collide;
pub mod connor;
pub mod connor_auto;
pub mod connor_inventory;
pub mod connor_mover;
pub mod connor_start;
pub mod connor_update;
pub mod conversation;
pub mod door;
pub mod dragon;
pub mod emitter;
pub mod events;
pub mod fight;
pub mod ground_anim;
pub mod gui_draw;
pub mod hazer;
pub mod help;
pub mod inventory;
pub mod item;
pub mod journey;
pub mod kq8r_menu;
pub mod kq8r_settings;
pub mod resolution;
pub mod lava_tile;
pub mod lucreto;
pub mod magic_map;
pub mod main_menu;
pub mod mandragore;
pub mod meters;
pub mod music;
pub mod named_anim;
pub mod panels;
pub mod portal;
pub mod potions;
pub mod push_tile;
pub mod rope;
pub mod save_export;
pub mod save_game;
pub mod save_import;
pub mod script;
pub mod shadow;
pub mod sound;
pub mod stats;
pub mod submenus;
pub mod swamp_tile;
pub mod talk;
pub mod terrain_drain;
pub mod trap;
pub mod tile_puzzle;
pub mod tile2;
pub mod tile3;
pub mod tower_skeleton;
pub mod turn_keys;
pub mod water;
pub mod weapons;
pub mod world;

/// The original's update rate (`KQGame::FPSLimit 15`); every per-update
/// value in the rules assumes it.
pub const UPDATES_PER_SECOND: f64 = 15.0;
