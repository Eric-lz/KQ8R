# Mandatory Main-Quest Test Checklist

A world-by-world checklist of **only the strictly mandatory** cutscenes, puzzles, boss gates, and world portals required to complete *King's Quest: Mask of Eternity* from start to finish (all side quests, optional shops, and optional gear excluded).

There are **53 mandatory checkpoints** total. All coordinates, item names, and required flags were read from the scripts in `MASK/data/<World>/kq.vol`, though these individual launch commands are **not tested** live.

## How to use these commands

- Run commands from `c:\Games\KQ8R` in PowerShell using `.\target\release\kq8r.exe`.
- Every command uses `--skip-menu` to drop straight into the world, and pre-loads the required items (`--command "give ..."`) and script flags (`--command "set ..."`) for that specific checkpoint.
- If a spawn lands a few steps off or behind a wall, press **`F`** (free camera) + **`F5`** (teleport Connor to camera).
- Helpful debug keys while testing:
  - **`F3`** — toggle God mode (or add `--god` to any command)
  - **`F4`** — toggle monster AI (or add `--no-ai` to any command)
  - **`F5`** — teleport Connor to the free camera (`F` toggles free camera)
  - **`F10`** — open the visual Debug Menu to grant any item or unlock the Magic Map
  - **`~`** — open the script console
- Status tags: `[ ]` = needs live test, `[~]` = recently fixed/verified in `STATUS.md` / `MODLOG.md` (re-check optional).

---

## 1. Daventry (9)

- **[ ] 1.1 Opening intro cutscene** (`Daventry` `--begin`)
  ```powershell
  .\target\release\kq8r.exe --world Daventry --skip-menu --begin
  ```
  *Check:* Intro finishes without hanging; control returns with the first shard (`Piece1A`).

- **[ ] 1.2 Wizard first meeting & Magic Map cutscene** (`Wizard`)
  ```powershell
  .\target\release\kq8r.exe --world Daventry --skip-menu --at 193200,198300,-1.57
  ```
  *Check:* Talk to Wizard → `Piece1A` becomes `Piece1`/`Mask1`, Magic Map cutscene plays, control returns.

- **[ ] 1.3 Watermill tree & Rope-and-Hook** (`milltree` → `ropenhok`, needed for ropes across the game)
  ```powershell
  .\target\release\kq8r.exe --world Daventry --skip-menu --at 188500,236500,0 --command "give SmallAx 1",1
  ```
  *Check:* Chop tree with axe → wheel stops → climb wheel (`186960, 228016`) and grab `RopeAndHook`.

- **[ ] 1.4 Church urn & Shadow Monster first encounter** (`urn1` → `sdwtrap1`)
  ```powershell
  .\target\release\kq8r.exe --world Daventry --skip-menu --command "move Connor 0 215500 185200 8362 0 0 1.57",2
  ```
  *Check:* Push `urn1` → secret passage opens → enter Shadow portal (`235000, 183000`) → Shadow Monster scene returns Connor to Daventry.

- **[ ] 1.5 Hero's Tomb door & coffin lid** (`tombdor2` → `coffnlid` → `RingOfDeadHero`)
  ```powershell
  .\target\release\kq8r.exe --world Daventry --skip-menu --command "move Connor 0 225800 308500 19880 0 0 0",2 --command "give SmallAx 1",1
  ```
  *Check:* Break `tombdor2` with axe → push `coffnlid` → take `RingOfDeadHero`.

- **[ ] 1.6 Wizard's Ring of Light ritual cutscene** (`Wizard`)
  ```powershell
  .\target\release\kq8r.exe --world Daventry --skip-menu --at 193200,198300,-1.57 --command "set Daventry::Wizard::metConnor 2",1 --command "give RingOfDeadHero 1",1 --command "give Candle 1",1 --command "give Ashes 1",1
  ```
  *Check:* Give all three items to Wizard → ritual cutscene plays → receive `RingOfLight`, control returns.

- **[ ] 1.7 Banish Shadow Monster → enter Castle Daventry** (`sdwtrap1` → `CastleD`)
  ```powershell
  .\target\release\kq8r.exe --world Daventry --skip-menu --at 233500,183000,1.57 --command "give RingOfLight 1",1
  ```
  *Check:* Step into portal with `RingOfLight` → loads `CastleD`.

- **[ ] 1.8 Unlock Keep gate & enter Death Portal** (`KeepDoor` → `portal1` → `DeadCity`)
  ```powershell
  .\target\release\kq8r.exe --world Daventry --skip-menu --command "move Connor 0 217415 279500 19163 0 0 0",2 --command "give KeepKey 1",1
  ```
  *Check:* Use `KeepKey` on gate → gate opens & teleport earned → enter `portal1` (`158281, 310618, 9742`) → loads `DeadCity`.

- **[ ] 1.9 *(Return after Swamp)* Ugly Beast → Unicorn cutscene** (`Uglybeast` → `DarkPyramid`, required for Gnome → Snowexit)
  ```powershell
  .\target\release\kq8r.exe --world Daventry --skip-menu --command "move Connor 0 260512 299939 18616 0 0 1.05",2 --command "give UniHorn 1",1
  ```
  *Check:* Use `UniHorn` on `Uglybeast` → transforms into Unicorn → gives `DarkPyramid`, control returns.

---

## 2. Castle Daventry (`CastleD`) (2)

- **[ ] 2.1 Magic Mirror Lucreto cutscene** (`mirror1`)
  ```powershell
  .\target\release\kq8r.exe --world CastleD --skip-menu --command "move Connor 0 42200 104300 1000 0 0 1.0",2
  ```
  *Check:* Click `mirror1` while spinning → Lucreto appears and speaks → mirror spins down, control returns.

- **[ ] 2.2 Fireplace secret door & Keep Key** (`cdlght1` → `firedor` → `keepkeys`)
  ```powershell
  .\target\release\kq8r.exe --world CastleD --skip-menu --command "move Connor 0 14400 102479 1000 0 0 -1.57",2
  ```
  *Check:* Click candlestick → `firedor` opens → pick up `KeepKey`.

---

## 3. Dimension of Death (`DeadCity`) (7)

- **[ ] 3.1 Ladle chest** (`cchstld` → `Ladle`, required later for Swamp cauldron)
  ```powershell
  .\target\release\kq8r.exe --world DeadCity --skip-menu --command "move Connor 0 161852 121800 3775 0 0 0",2 --god
  ```
  *Check:* Open `cchstld` → receive `Ladle`.

- **[ ] 3.2 Skeleton King boss & drawbridge lever** (`Skelking` → `lever1`)
  ```powershell
  .\target\release\kq8r.exe --world DeadCity --skip-menu --at 123016,180800,0 --command "give BroadSword 1",1 --command "give ChainMailSuit 1",1 --god
  ```
  *Check:* Kill `Skelking` → pull `lever1` (`119325, 203159, 1243`) → drawbridge lowers.

- **[ ] 3.3 Good Skull statue → Feather** (`skstatbs` → `Feather`)
  ```powershell
  .\target\release\kq8r.exe --world DeadCity --skip-menu --at 217250,203200,0 --command "give GoodSkull 1",1
  ```
  *Check:* Use `GoodSkull` on statue → statue animates and `Feather` can be collected.

- **[~] 3.4 Scales of Justice puzzle** (`scale`, recently confirmed live)
  ```powershell
  .\target\release\kq8r.exe --world DeadCity --skip-menu --command "move Connor 0 217450 49140 5310 0 0 1.57",2 --command "give Feather 1",1
  ```
  *Check:* Place `Feather` on dish → step onto opposite dish → scales balance and unlock progression.

- **[ ] 3.5 River of Death boat & paddle** (`boat02`)
  ```powershell
  .\target\release\kq8r.exe --world DeadCity --skip-menu --command "move Connor 0 60812 195000 900 0 0 0",2 --command "give Paddle 1",1
  ```
  *Check:* Board/paddle `boat02` across the river cleanly.

- **[ ] 3.6 Azriel encounter & doors** (`azrieltp`)
  ```powershell
  .\target\release\kq8r.exe --world DeadCity --skip-menu --command "move Connor 0 237333 138500 6500 0 0 0",2 --command "set DeadCity::Azriel::TrapOn true",1
  ```
  *Check:* Walk into trap → Azriel cutscene plays → `ltddoor5`/`rtddoor5` open, control returns.

- **[ ] 3.7 Exit portal** (`DeadCity` → `Swamp`)
  ```powershell
  .\target\release\kq8r.exe --world DeadCity --skip-menu --command "move Connor 0 182200 42200 864 0 0 0",2
  ```
  *Check:* Step into portal → loads `Swamp`.

---

## 4. Swamp (5)

- **[ ] 4.1 Witch's poison cauldron cutscene & Unicorn Horn** (`kettle` + nearby `UniHorn`)
  ```powershell
  .\target\release\kq8r.exe --world Swamp --skip-menu --at 165484,29728,3.14 --command "give Ladle 1",1 --god
  ```
  *Check:* Use `Ladle` on `kettle` → Lucreto/Witch cutscene plays, poison shuts off, control returns; grab `UniHorn` (`166700, 29811, 7435`).

- **[ ] 4.2 Swamp Henchman boss & Mask Piece #2 chest** (`Swhnchmn` → `Chest1` → `Piece2` + `hmhand`)
  ```powershell
  .\target\release\kq8r.exe --world Swamp --skip-menu --command "move Connor 0 147900 31300 14530 0 0 -1.69",2 --command "give SkelKingSword 1",1 --command "give ChainMailSuit 1",1 --god
  ```
  *Check:* Kill Henchman → death cutscene plays → open `Chest1` (`140666, 31229, 14330`) → receive `Piece2`/`Mask2`.

- **[~] 4.3 Tile puzzle door & floor** (`Rtswdoor` → `tiletrap`)
  ```powershell
  .\target\release\kq8r.exe --world Swamp --skip-menu --command "move Connor 0 65288 96800 16325 0 0 0",2 --command "give hmhand 1",1
  ```
  *Check:* Use `hmhand` on `Rtswdoor` → doors open, Connor enters tile puzzle mode and can cross without softlocking.

- **[ ] 4.4 Pull chains & lever door** (`pulchain`)
  ```powershell
  .\target\release\kq8r.exe --world Swamp --skip-menu --command "move Connor 0 40800 92755 16545 0 0 -1.57",2
  ```
  *Check:* Pull both chains → camera cutscene shows lever door opening, control returns.

- **[ ] 4.5 Exit portal** (`Swamp` → `Gnome`)
  ```powershell
  .\target\release\kq8r.exe --world Swamp --skip-menu --command "move Connor 0 160000 17200 6180 0 0 3.14",2
  ```
  *Check:* Step into `swpgate5` → loads `Gnome`.

---

## 5. Underground Realm of the Gnomes (`Gnome`) (5)

- **[ ] 5.1 Fusebox lights** (`fusebox`)
  ```powershell
  .\target\release\kq8r.exe --world Gnome --skip-menu --command "move Connor 0 97000 127000 15525 0 0 1.57",2 --command "give ShardFuse 1",1
  ```
  *Check:* Use `ShardFuse` on `fusebox` → tunnel lights switch on.

- **[ ] 5.2 Rotating bridge & brick wall** (`rotbrdg` + `brikwall`)
  ```powershell
  .\target\release\kq8r.exe --world Gnome --skip-menu --command "move Connor 0 83806 70500 17225 0 0 0",2
  ```
  *Check:* Rotate bridge and cross cleanly; then test `brikwall` (`move Connor 0 100000 121800 14915 0 0 0` in console).

- **[ ] 5.3 Crystal Altar vision cutscene** (`gcplode1` + `gcpsw` → `CrystalPyramid`)
  ```powershell
  .\target\release\kq8r.exe --world Gnome --skip-menu --command "move Connor 0 99844 150800 15000 0 0 0",2 --command "give LodeStone 1",1 --command "give DarkPyramid 1",1
  ```
  *Check:* Place `LodeStone` and `DarkPyramid` on altar → flip switch → Lucreto/Hector vision cutscene plays → take `CrystalPyramid`.

- **[ ] 5.4 Sage Gnome conversation** (`sagegnm`)
  ```powershell
  .\target\release\kq8r.exe --world Gnome --skip-menu --command "move Connor 0 33500 101535 17475 0 0 -1.57",2
  ```
  *Check:* Speak to Sage Gnome → dialogue completes cleanly.

- **[ ] 5.5 Pool Portal** (`Gnome` → `Barren`) *(note: `BlackDiamond` is also picked up in Gnome)*
  ```powershell
  .\target\release\kq8r.exe --world Gnome --skip-menu --command "move Connor 0 103825 35200 17675 0 0 3.14",2
  ```
  *Check:* Step into `poolport` → loads `Barren`.

---

## 6. Barren Region (`Barren`) (6)

- **[ ] 6.1 Stone of Order altar & Shaftman** (`Altar1` → `Shaftman` → `MetalShaft`)
  ```powershell
  .\target\release\kq8r.exe --world Barren --skip-menu --command "move Connor 0 64100 94500 11922 0 0 0",2 --command "give StoneOrder 1",1
  ```
  *Check:* Use `StoneOrder` on `Altar1` → cutscene plays → talk to `Shaftman` (`75858, 90167, 11735`) → receive `MetalShaft`.

- **[~] 6.2 Weirdling Pike-crafting cutscene** (`TW_WEIRD` → `Pike`, recently confirmed live)
  ```powershell
  .\target\release\kq8r.exe --world Barren --skip-menu --command "move Connor 0 142250 131200 1744 0 0 1.57",2 --command "give MetalShaft 1",1 --command "give BlackDiamond 1",1
  ```
  *Check:* Give both items to Weirdling → forging cutscene finishes → receive `Pike`, control returns.

- **[ ] 6.3 Basilisk fight, tongue & Fire Gem** (`Basilisk` → `BasiliskTongue` + `FireGem`)
  ```powershell
  .\target\release\kq8r.exe --world Barren --skip-menu --at 125500,67500,-1.57 --command "give Pike 1",1 --god
  ```
  *Check:* Kill Basilisk with `Pike` → cutscene plays → collect `BasiliskTongue` (`126129, 68511`) and `FireGem`.

- **[~] 6.4 7-Gong lava bridge puzzle** (`gong1`–`gong7`, recently fixed, needs full 7-gong live pass)
  ```powershell
  .\target\release\kq8r.exe --world Barren --skip-menu --command "move Connor 0 185075 237350 5750 0 0 0",2 --command "give LongBow 1",1 --god
  ```
  *Check:* Shoot all 7 gongs in order → colours light up, camera cuts cleanly, bridge rises and can be crossed.

- **[ ] 6.5 Symbol lock safe & Mask Piece #3 cutscene** (`safedoor` / `CHEST1` → `Piece3`)
  ```powershell
  .\target\release\kq8r.exe --world Barren --skip-menu --command "move Connor 0 26852 21000 3900 0 0 3.14",2 --god
  ```
  *Check:* Solve symbol lock → open `CHEST1` (`26800, 33500, 3023`) → 4-camera cutscene gives `Piece3`/`Mask3`. *(Also verify `DragonKey` pickup in Barren.)*

- **[~] 6.6 Vent pipes & steam elevator** (`ventpipe` + `Elevator` → `portal6` → `IceWorld`)
  ```powershell
  .\target\release\kq8r.exe --world Barren --skip-menu --command "move Connor 0 12362 34401 3500 0 0 3.14",2 --command "give PipeCap1 1",1 --command "give PipeCap1 1",1 --god
  ```
  *Check:* Cap both pipes → ride elevator to top → step into `portal6` → loads `IceWorld`.

---

## 7. Frozen Reaches (`IceWorld`) (7)

- **[ ] 7.1 Crystal Dragon & Crystal Door** (`DragQeen` → `cryslock`)
  ```powershell
  .\target\release\kq8r.exe --world IceWorld --skip-menu --command "move Connor 0 334000 326000 23500 0 0 -0.8",2 --command "give DragonKey 1",1 --god
  ```
  *Check:* Use `DragonKey` on Crystal Dragon → cutscene plays → activate `cryslock` (`337244, 322225, 26337`) → crystal doors open.

- **[~] 7.2 Ice Lord & Lucreto grate cutscene** (`iceLucTrap`, recently fixed, needs live eye-check)
  ```powershell
  .\target\release\kq8r.exe --world IceWorld --skip-menu --command "move Connor 0 270924 499500 36861 0 0 3.14",2 --god --no-ai
  ```
  *Check:* Walk south onto grate → full Lucreto/Icelord/Sentry cutscene completes with no hang or blink, +50,000 XP, control returns.

- **[~] 7.3 Freeing the Gryphon King** (`jaillock` / `lrdjail1`, `gwings` fix needs live eye-check)
  ```powershell
  .\target\release\kq8r.exe --world IceWorld --skip-menu --command "move Connor 0 272970 488201 36761 0 0 0.7",2 --command "give JailKey 1",1 --god --no-ai
  ```
  *Check:* Use `JailKey` on `jaillock` → jailbreak cutscene plays cleanly with wings attached → talk to Gryphon King for `BlueAdamant`.

- **[ ] 7.4 Electric chair / lightning machine** (`elchair` → `IceShard`)
  ```powershell
  .\target\release\kq8r.exe --world IceWorld --skip-menu --command "move Connor 0 268200 488434 36765 0 0 -1.57",2 --command "give GreenMushroomPiece 1",1 --command "give BasiliskTongue 1",1 --command "give BlueAdamant 1",1 --god --no-ai
  ```
  *Check:* Place all 3 items in `elchair` → flip control switch → produces `IceShard`.

- **[ ] 7.5 Ice pool melt** (`icewater` → `IceLever`)
  ```powershell
  .\target\release\kq8r.exe --world IceWorld --skip-menu --command "move Connor 0 270785 486200 31410 0 0 3.14",2 --command "give IceShard 1",1 --command "give FireGem 1",1 --god --no-ai
  ```
  *Check:* Use `IceShard` then `FireGem` on `icewater` → melt cutscene plays → receive `IceLever`.

- **[ ] 7.6 Mask vault door & Mask Piece #4 cutscene** (`ilmskdrl` → `lrdchest` → `Piece4`)
  ```powershell
  .\target\release\kq8r.exe --world IceWorld --skip-menu --command "move Connor 0 274200 498890 31639 0 0 1.57",2 --command "give IceLever 1",1 --command "give Piece3 1",1 --god --no-ai
  ```
  *Check:* Use `IceLever` on `ilmskdrl` → open `lrdchest` (`281109, 499696, 31666`) → cutscene gives `Piece4`/`Mask4`.

- **[ ] 7.7 Exit portal** (`IceWorld` → `Snowexit`)
  ```powershell
  .\target\release\kq8r.exe --world IceWorld --skip-menu --command "move Connor 0 182929 507500 25376 0 0 0",2 --god --no-ai
  ```
  *Check:* Step into portal → loads `Snowexit`.

---

## 8. Snowexit (1)

- **[ ] 8.1 Crystal Pyramid Archon cutscene & portal** (`shpyrmid` → `portal4` → `temple1`)
  ```powershell
  .\target\release\kq8r.exe --world Snowexit --skip-menu --command "move Connor 0 113808 76139 16698 0 0 0",2 --command "give CrystalPyramid 1",1 --command "give Piece3 1",1 --command "give Piece4 1",1
  ```
  *Check:* Use `CrystalPyramid` on `shpyrmid` → Archon cutscene plays → walk north into `portal4` (`113521, 84835, 15870`) → `w32mdl_1` movie plays and loads `temple1`.

---

## 9. Realm of the Sun — Temple 1 (`temple1`) (3)

- **[ ] 9.1 Archon entrance & Truth Key** (`archon` + `truthkey`)
  ```powershell
  .\target\release\kq8r.exe --world temple1 --skip-menu --command "give MarbleTablet0 1",1 --god
  ```
  *Check:* Archon opens `door02a/b`; cross invisible bridge and collect `truthkey` (`86098, 107378, 6019`).

- **[ ] 9.2 Truth Door & Temple Sword / Marble Tablet #1 cutscene** (`door01a` → `swordget`)
  ```powershell
  .\target\release\kq8r.exe --world temple1 --skip-menu --command "move Connor 0 104500 76687 6049 0 0 1.57",2 --command "give TruthKey 1",1 --command "give MarbleTablet0 1",1 --god
  ```
  *Check:* Unlock `door01a` → take Temple Sword → 3P→FP→3P tablet cutscene gives `TempleSword` and `MarbleTablet1`.

- **[ ] 9.3 Temple 1 exit door** (`exitdr1` → `temple2`)
  ```powershell
  .\target\release\kq8r.exe --world temple1 --skip-menu --command "move Connor 0 62290 113100 5560 0 0 2.68",2 --command "give MarbleTablet1 1",1
  ```
  *Check:* Use `MarbleTablet1` on `exitdr1` → doors open → enter portal to `temple2`.

---

## 10. Realm of the Sun — Temple 2 (`temple2`) (4)

- **[ ] 10.1 Push book → Light Key & Light Door** (`pushbook` → `litekey` → `door01a`)
  ```powershell
  .\target\release\kq8r.exe --world temple2 --skip-menu --command "move Connor 0 121200 70510 6750 0 0 1.57",2 --god
  ```
  *Check:* Push book → `LightKey` spawns → unlock `door01a` (`100017, 97011, 6555`).

- **[ ] 10.2 Mask Piece #5 cutscene** (`masktrap` / `gldchest` → `Piece5`)
  ```powershell
  .\target\release\kq8r.exe --world temple2 --skip-menu --command "move Connor 0 88670 86324 4769 0 0 -1.57",2 --god
  ```
  *Check:* Walk west toward chest → 7-camera cutscene plays → receive `Piece5`/`Mask5`, control returns.

- **[ ] 10.3 Purify cauldron & Temple Armor / Marble Tablet #2 cutscene** (`cauldrn` → `armorget`)
  ```powershell
  .\target\release\kq8r.exe --world temple2 --skip-menu --command "move Connor 0 121302 126800 6035 0 0 0",2 --command "give MaskMedalian 1",1 --command "give MarbleTablet1 1",1 --god
  ```
  *Check:* Use `MaskMedalian` on `cauldrn` → pick up Temple Armor → cutscene equips `TempleArmor` and gives `MarbleTablet2`.

- **[ ] 10.4 Temple 2 exit door** (`exitdr1` → `temple3`)
  ```powershell
  .\target\release\kq8r.exe --world temple2 --skip-menu --command "move Connor 0 90250 111650 6075 0 0 2.5",2 --command "give MarbleTablet2 1",1
  ```
  *Check:* Use `MarbleTablet2` on `exitdr1` → doors open → enter portal to `temple3`.

---

## 11. Realm of the Sun — Temple 3 (`temple3`) (3)

- **[ ] 11.1 Hall of Order tile puzzle & Order Key** (`order01`–`order09` → `door03a` → `OrderKey`)
  ```powershell
  .\target\release\kq8r.exe --world temple3 --skip-menu --command "move Connor 0 100000 128000 4000 0 0 0",2 --god
  ```
  *Check:* Solve the 3×3 floor puzzle → `door03a/b` open → pick up `OrderKey` (`100000, 140830, 5100`).

- **[ ] 11.2 Push urn, Order Door & Grail / Marble Tablet #3 cutscene** (`pushurn` + `door01a` → `grailget`)
  ```powershell
  .\target\release\kq8r.exe --world temple3 --skip-menu --command "move Connor 0 132000 100000 3030 0 0 1.57",2 --command "give OrderKey 1",1 --command "give MarbleTablet2 1",1 --god
  ```
  *Check:* Unlock `door01a` → take `grail` (`137391, 100000, 4250`) → cutscene gives `Grail` and `MarbleTablet3`. *(Also test `pushurn` at `83775, 100000, 3040`.)*

- **[ ] 11.3 Temple 3 exit door** (`exitdr1` → `temple4`)
  ```powershell
  .\target\release\kq8r.exe --world temple3 --skip-menu --command "move Connor 0 98940 86180 3650 0 0 2.2",2 --command "give MarbleTablet3 1",1
  ```
  *Check:* Use `MarbleTablet3` on `exitdr1` → doors open → enter portal to `temple4`.

---

## 12. Realm of the Sun — Finale (`temple4`) (1)

- **[ ] 12.1 Lucreto final boss, Mask assembly & ending credits** (`vortrap` → `lucfight` → `altar`)
  ```powershell
  .\target\release\kq8r.exe --world temple4 --skip-menu --command "give Piece1 1",1 --command "give Piece2 1",1 --command "give Piece3 1",1 --command "give Piece4 1",1 --command "give Piece5 1",1 --command "give TempleSword 1",1 --command "give TempleArmor 1",1 --god
  ```
  *Check:* Walk forward for Lucreto's entrance → defeat Lucreto with `TempleSword` → click `altar` with a Mask Piece → all 5 pieces assemble → ending movie (`W32ndg_1`) and Credits run cleanly.
