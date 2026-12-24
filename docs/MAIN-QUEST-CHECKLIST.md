# Mandatory Main-Quest Test Checklist (Backwards-Verified)

A world-by-world checklist of **only the strictly mandatory** cutscenes, puzzles, boss gates, and world portals required to complete *King's Quest: Mask of Eternity* from start to finish, verified by tracing dependencies backwards from `temple4/altar.cs` back to `Daventry`.

There are **50 mandatory checkpoints** total (counted across all 12 world sections below). All coordinates, item names, and required flags were read from the scripts and `.kq` files in `MASK/data/<World>/kq.vol`; individual launch commands are **not tested** live.

### Removed as proven optional

The following 7 items from the first pass are **not** required to finish the game:
- `CastleD/mirror1` — Lucreto's Magic Mirror speech (optional cutscene; does not block `KeepKey`).
- `DeadCity/boat02` — River of Death boatman (optional dialogue/shortcut; does not gate `ltddoor2`/`ltddoor5` or `portaltp`).
- `Gnome/sagegnm` — Sage Gnome conversation (optional teleport/lore dialogue; does not block `CrystalPyramid` or `poolport`).
- `IceWorld/lrdjail1` — Freeing the Gryphon King (only gives `BlueAdamant` for the optional Electric Chair).
- `IceWorld/elchair` — Electric Chair / lightning machine (only grants a stats/XP bonus: `+100` health, `+10` short damage, `+5` long damage, `+25,000` XP).
- `temple2/cauldrn` — Purifying the healing cauldron (optional healing fountain/XP; does not gate `armorget` or `exitdr1`).
- `temple3/Pushurn` — Pushing the decorative urn (only opens wall niches `t3niche0.01/02`; does not gate `OrderKey` or `grailget`).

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
  - *Required for:* Starting `Piece1A` (needed for 1.2 → `Piece1` → 12.1 `temple4/altar`).
  ```powershell
  .\target\release\kq8r.exe --world Daventry --skip-menu --begin
  ```
  *Check:* Intro finishes without hanging; control returns with `Piece1A`.

- **[ ] 1.2 Wizard first meeting & Magic Map cutscene** (`Wizard`)
  - *Required for:* Converts `Piece1A` into `Piece1` + `Mask1` (needed for 12.1 `temple4/altar`) and grants the Magic Map.
  ```powershell
  .\target\release\kq8r.exe --world Daventry --skip-menu --at 193200,198300,-1.57
  ```
  *Check:* Talk to Wizard → `Piece1A` becomes `Piece1`/`Mask1`, Magic Map cutscene plays, control returns.

- **[ ] 1.3 Watermill tree & Rope-and-Hook** (`milltree` → `ropenhok`)
  - *Required for:* `RopeAndHook` (needed for rope climbs throughout the game).
  ```powershell
  .\target\release\kq8r.exe --world Daventry --skip-menu --at 188500,236500,0 --command "give SmallAx 1",1
  ```
  *Check:* Chop tree with axe → wheel stops → climb wheel (`186960, 228016`) and grab `RopeAndHook`.

- **[ ] 1.4 Church urn & Shadow Monster first encounter** (`urn1` → `sdwtrap1`)
  - *Required for:* Sets `Daventry::ShadowMonster::metConnor = 1`, which unlocks the Wizard's spell list (`metConnor = 2`) for 1.6.
  ```powershell
  .\target\release\kq8r.exe --world Daventry --skip-menu --command "move Connor 0 215500 185200 8362 0 0 1.57",2
  ```
  *Check:* Push `urn1` → secret passage opens → enter Shadow portal (`235000, 183000`) → Shadow Monster scene returns Connor to Daventry.

- **[ ] 1.5 Hero's Tomb door & coffin lid** (`tombdor2` → `coffnlid`)
  - *Required for:* `RingOfDeadHero` (needed for 1.6 Wizard ritual).
  ```powershell
  .\target\release\kq8r.exe --world Daventry --skip-menu --command "move Connor 0 225800 308500 19880 0 0 0",2 --command "give SmallAx 1",1
  ```
  *Check:* Break `tombdor2` with axe → push `coffnlid` → take `RingOfDeadHero`.

- **[ ] 1.6 Wizard's Ring of Light ritual cutscene** (`Wizard`)
  - *Required for:* `RingOfLight` (needed for 1.7 to enter `CastleD`).
  ```powershell
  .\target\release\kq8r.exe --world Daventry --skip-menu --at 193200,198300,-1.57 --command "set Daventry::Wizard::metConnor 2",1 --command "give RingOfDeadHero 1",1 --command "give Candle 1",1 --command "give Ashes 1",1
  ```
  *Check:* Give all three items to Wizard → ritual cutscene plays → receive `RingOfLight`, control returns.

- **[ ] 1.7 Banish Shadow Monster → enter Castle Daventry** (`sdwtrap1` → `CastleD`)
  - *Required for:* Entering `CastleD` (needed for 2.1 `KeepKey`).
  ```powershell
  .\target\release\kq8r.exe --world Daventry --skip-menu --at 233500,183000,1.57 --command "give RingOfLight 1",1
  ```
  *Check:* Step into portal with `RingOfLight` → loads `CastleD`.

- **[ ] 1.8 Unlock Keep gate & enter Death Portal** (`KeepDoor` → `portal1` → `DeadCity`)
  - *Required for:* Entering `DeadCity` (needed for 3.1 `Ladle` and 3.7 `Swamp` portal).
  ```powershell
  .\target\release\kq8r.exe --world Daventry --skip-menu --command "move Connor 0 217415 279500 19163 0 0 0",2 --command "give KeepKey 1",1
  ```
  *Check:* Use `KeepKey` on gate → gate opens & teleport earned → enter `portal1` (`158281, 310618, 9742`) → loads `DeadCity`.

- **[ ] 1.9 *(Return after Swamp)* Ugly Beast → Unicorn cutscene** (`Uglybeast` → `Unicorn`)
  - *Required for:* `DarkPyramid` (needed for 5.3 Gnome altar → `CrystalPyramid` → 8.1 `Snowexit`).
  ```powershell
  .\target\release\kq8r.exe --world Daventry --skip-menu --command "move Connor 0 260512 299939 18616 0 0 1.05",2 --command "give UniHorn 1",1
  ```
  *Check:* Use `UniHorn` on `Uglybeast` → transforms into Unicorn → gives `DarkPyramid`, control returns.

---

## 2. Castle Daventry (`CastleD`) (1)

- **[ ] 2.1 Fireplace secret door & Keep Key** (`cdlght1` → `firedor` → `keepkeys`)
  - *Required for:* `KeepKey` (needed for 1.8 to open Daventry's Keep gate to `DeadCity`).
  ```powershell
  .\target\release\kq8r.exe --world CastleD --skip-menu --command "move Connor 0 14400 102479 1000 0 0 -1.57",2
  ```
  *Check:* Click candlestick → `firedor` opens → pick up `KeepKey`.

---

## 3. Dimension of Death (`DeadCity`) (7)

- **[ ] 3.1 Ladle chest** (`cchstld`)
  - *Required for:* `Ladle` (needed for 4.5 Swamp `kettle` → `Snail` spawns `swpgate5` to `Gnome`).
  ```powershell
  .\target\release\kq8r.exe --world DeadCity --skip-menu --command "move Connor 0 161852 121800 3775 0 0 0",2 --god
  ```
  *Check:* Open `cchstld` → receive `Ladle`.

- **[ ] 3.2 Skeleton King boss & drawbridge lever** (`Skelking` → `lever1`)
  - *Required for:* `lever1` lowers the drawbridge to the `GoodSkull` / `skstatbs` area (3.3). `lever1.cs` requires `Skelking` to be dead first and accepts `AzrielHammer` or close click.
  ```powershell
  .\target\release\kq8r.exe --world DeadCity --skip-menu --at 123016,180800,0 --command "give BroadSword 1",1 --command "give ChainMailSuit 1",1 --command "give AzrielHammer 1",1 --god
  ```
  *Check:* Kill `Skelking` → hit/pull `lever1` (`119325, 203159, 1243`) → drawbridge lowers.

- **[ ] 3.3 Good Skull statue → Feather** (`skstatbs`)
  - *Required for:* `Feather` (needed for 3.6 Scales of Justice).
  ```powershell
  .\target\release\kq8r.exe --world DeadCity --skip-menu --at 217250,203200,0 --command "give GoodSkull 1",1
  ```
  *Check:* Use `GoodSkull` on statue → statue animates and `Feather` can be collected.

- **[ ] 3.4 Laser / Tiki Reflector Paddle puzzle** (`Scary2` / `laserctr` → `ltddoor2`/`rtddoor2`)
  - *Required for:* `LASERCTR.CS` explodes the barrier and opens `ltddoor2`/`rtddoor2`, gating access toward the exit portal (`portaltp`).
  ```powershell
  .\target\release\kq8r.exe --world DeadCity --skip-menu --command "move Connor 0 175006 56900 1177 0 0 0",2 --command "give Paddle 1",1 --god
  ```
  *Check:* Place `Paddle` on the Tiki reflector (`Scary2` at `175006, 58451, 1177`; `dpaddle` is at `172291, 74689, 2114`) → laser hits `laserctr` (`182192, 62460, 2477`) → lasers shut off and `ltddoor2`/`rtddoor2` open.

- **[ ] 3.5 Azriel encounter & doors** (`azrieltp`)
  - *Required for:* Opens `ltddoor5`/`rtddoor5` in the Dimension of Death progression path.
  ```powershell
  .\target\release\kq8r.exe --world DeadCity --skip-menu --command "move Connor 0 237333 138500 6500 0 0 0",2 --command "set DeadCity::Azriel::TrapOn true",1
  ```
  *Check:* Walk into trap → Azriel cutscene plays → `ltddoor5`/`rtddoor5` open, control returns.

- **[~] 3.6 Scales of Justice puzzle** (`scale`, recently confirmed live in DC-1..DC-8)
  - *Required for:* Sets `DeadCity::Scales::Complete = true` (completes the `HEART` / Scales trial).
  ```powershell
  .\target\release\kq8r.exe --world DeadCity --skip-menu --command "move Connor 0 217450 49140 5310 0 0 1.57",2 --command "give Feather 1",1
  ```
  *Check:* Place `Feather` on dish → step onto opposite dish → scales balance and set `DeadCity::Scales::Complete = true`.

- **[ ] 3.7 Exit portal** (`portaltp` → `Swamp`)
  - *Required for:* Entering `Swamp` (needed for 4.1 `Piece2` and 4.5 `UniHorn` / `swpgate5`).
  ```powershell
  .\target\release\kq8r.exe --world DeadCity --skip-menu --command "move Connor 0 182200 42200 864 0 0 0",2
  ```
  *Check:* Step into portal → loads `Swamp`.

---

## 4. Swamp (6)

- **[ ] 4.1 Swamp Henchman boss & Mask Piece #2 chest** (`Swhnchmn` → `Chest1`)
  - *Required for:* `Piece2` + `Mask2` (needed for 12.1 `temple4/altar`) and `hmhand` (needed for 4.2 `Rtswdoor`).
  ```powershell
  .\target\release\kq8r.exe --world Swamp --skip-menu --command "move Connor 0 147900 31300 14530 0 0 -1.69",2 --command "give SkelKingSword 1",1 --command "give ChainMailSuit 1",1 --god
  ```
  *Check:* Kill Henchman → death cutscene plays and drops `hmhand` (`148200, 31000, 14400`) → open `Chest1` (`140666, 31229, 14330`) → receive `Piece2`/`Mask2`.

- **[~] 4.2 Tile puzzle door & floor** (`Rtswdoor` → `tiletrap`, FP transition confirmed live)
  - *Required for:* Entry to the tile room leading to `pulchain` (4.3).
  ```powershell
  .\target\release\kq8r.exe --world Swamp --skip-menu --command "move Connor 0 65288 96800 16325 0 0 0",2 --command "give hmhand 1",1
  ```
  *Check:* Use `hmhand` on `Rtswdoor` → doors open, Connor enters tile puzzle mode and can cross without softlocking.

- **[ ] 4.3 Pull chains, lever door & Fiend lever** (`pulchain` → `levrdor.01` → `fienlevr` → `ShortBow`)
  - *Required for:* `ShortBow` (needed by `SWITCH01.CS` in 4.4 to open `keepgate`).
  ```powershell
  .\target\release\kq8r.exe --world Swamp --skip-menu --command "move Connor 0 40800 92755 16545 0 0 -1.57",2
  ```
  *Check:* Pull both chains (`pulchin.01/02`) → `levrdor.01` opens → pull `fienlvr.01` (`42338, 100959, 17930`) → obtain `ShortBow`.

- **[ ] 4.4 Swamp Witch boss & Keep Gate switch** (`Swmpwich` + `switch01` → `keepgate`)
  - *Required for:* `SWITCH01.CS` requires `Swmpwich` dead and `ShortBow` in inventory to open `keepgate`, granting access to the cauldron / portal courtyard (`kettle`, `swpgate5`).
  ```powershell
  .\target\release\kq8r.exe --world Swamp --skip-menu --at 159699,22500,3.14 --command "give ShortBow 1",1 --command "give SkelKingSword 1",1 --god
  ```
  *Check:* Kill `Swmpwich` (`159699, 19929`) → shoot `switch01` (`159585, 31408, 6300`) with `ShortBow` → `keepgate` (`159632, 24700, 6380`) opens.

- **[ ] 4.5 Witch's poison cauldron cutscene & Unicorn Horn** (`kettle` → `Snail` + `UniHorn`)
  - *Required for:* `Snail.cs` loads `swpgate5.kq` (4.6 exit to `Gnome`); nearby `UniHorn` (`166700, 29811, 7435`) is needed for 1.9 (`DarkPyramid`).
  ```powershell
  .\target\release\kq8r.exe --world Swamp --skip-menu --at 165484,29728,3.14 --command "give Ladle 1",1 --god
  ```
  *Check:* Use `Ladle` on `kettle` → Lucreto/Witch & Snail cutscenes play, `swpgate5` spawns, control returns; grab `UniHorn`.

- **[ ] 4.6 Exit portal** (`swpgate5` → `Gnome`)
  - *Required for:* Entering `Gnome` (needed for 5.2 `BlackDiamond`, 5.3 `CrystalPyramid`, and 5.4 `poolport`).
  ```powershell
  .\target\release\kq8r.exe --world Swamp --skip-menu --command "move Connor 0 160000 17200 6180 0 0 3.14",2
  ```
  *Check:* Step into `swpgate5` → loads `Gnome`.

---

## 5. Underground Realm of the Gnomes (`Gnome`) (4)

- **[ ] 5.1 Rotating bridge & boulder / brick wall** (`rotbrdg` + `boulder`/`bouldtp2` → `brikwall`)
  - *Required for:* Clears `brikwall` (`100000, 123307, 14915`) blocking access to the Dragon / Crystal Altar cavern (5.2, 5.3).
  ```powershell
  .\target\release\kq8r.exe --world Gnome --skip-menu --command "move Connor 0 83806 70500 17225 0 0 0",2
  ```
  *Check:* Rotate bridge and cross cleanly; then push `boulder` (`103894, 90758, 20540`) into `bouldtp2` (`100100, 109250, 17470`) to trigger `brikwall` opening.

- **[ ] 5.2 Fusebox lights & Dragon boss** (`fusebox` → `Dragon` → `BlackDiamond`)
  - *Required for:* `fusebox` switches on tunnel lights and enables `Dragon` collision (`+64`); killing `Dragon` (`100117, 138250, 14901`) drops `BlackDiamond` (needed for 6.3 `Pike`).
  ```powershell
  .\target\release\kq8r.exe --world Gnome --skip-menu --command "move Connor 0 97000 127000 15525 0 0 1.57",2 --command "give ShardFuse 1",1 --command "give BroadSword 1",1 --god
  ```
  *Check:* Use `ShardFuse` (from `gem.cs`) on `fusebox` → lights turn on → defeat `Dragon` and collect `BlackDiamond`.

- **[ ] 5.3 Crystal Altar vision cutscene** (`gcplode1` + `gcpsw`)
  - *Required for:* `CrystalPyramid` (needed for 8.1 `Snowexit/shpyrmid` → `temple1`).
  ```powershell
  .\target\release\kq8r.exe --world Gnome --skip-menu --command "move Connor 0 99844 150800 15000 0 0 0",2 --command "give LodeStone 1",1 --command "give DarkPyramid 1",1
  ```
  *Check:* Place `LodeStone` and `DarkPyramid` on altar → flip switch → Lucreto/Hector vision cutscene plays → take `CrystalPyramid`.

- **[ ] 5.4 Pool Portal** (`poolport` → `Barren`)
  - *Required for:* Entering `Barren` (needed for 6.5 `Piece3` & `DragonKey`, and 6.6 `IceWorld`).
  ```powershell
  .\target\release\kq8r.exe --world Gnome --skip-menu --command "move Connor 0 103825 35200 17675 0 0 3.14",2
  ```
  *Check:* Step into `poolport` → loads `Barren`.

---

## 6. Barren Region (`Barren`) (6)

- **[~] 6.1 7-Gong lava bridge puzzle** (`gong1`–`gong7` → `dockup`, recently fixed, needs full 7-gong live pass)
  - *Required for:* `dockup.cs` line 133 gives `StoneOrder` (needed for 6.2 `Altar1` → `Shaftman` → `MetalShaft`).
  ```powershell
  .\target\release\kq8r.exe --world Barren --skip-menu --command "move Connor 0 185075 237350 5750 0 0 0",2 --command "give LongBow 1",1 --god
  ```
  *Check:* Shoot all 7 gongs in order → colours light up, camera cuts cleanly, bridge rises, and Connor receives `StoneOrder`.

- **[ ] 6.2 Stone of Order altar & Shaftman** (`Altar1` → `Shaftman`)
  - *Required for:* `MetalShaft` (needed for 6.3 `Weirdling` → `Pike`).
  ```powershell
  .\target\release\kq8r.exe --world Barren --skip-menu --command "move Connor 0 64100 94500 11922 0 0 0",2 --command "give StoneOrder 1",1
  ```
  *Check:* Use `StoneOrder` on `Altar1` → cutscene plays → talk to `Shaftman` (`75858, 90167, 11735`) → receive `MetalShaft`.

- **[~] 6.3 Weirdling Pike-crafting cutscene** (`TW_WEIRD`, recently confirmed live)
  - *Required for:* `Pike` (needed for 6.4 `Basilisk`).
  ```powershell
  .\target\release\kq8r.exe --world Barren --skip-menu --command "move Connor 0 142250 131200 1744 0 0 1.57",2 --command "give MetalShaft 1",1 --command "give BlackDiamond 1",1
  ```
  *Check:* Give both items to Weirdling → forging cutscene finishes → receive `Pike`, control returns.

- **[ ] 6.4 Basilisk fight, Dead Dwarf & Fire Gem** (`Basilisk` → `deaddwrf` + `FireGem`)
  - *Required for:* `FireGem` (needed for 7.4 `IceWorld/icewater`) and `RockKey` (dropped by `deaddwrf.cs` at `131218, 36950, 1826`, needed for 6.5 `rocklock`).
  ```powershell
  .\target\release\kq8r.exe --world Barren --skip-menu --at 125500,67500,-1.57 --command "give Pike 1",1 --god
  ```
  *Check:* Kill Basilisk with `Pike` → collect `FireGem` and interact with `deaddwrf` (`130918, 36480, 1806`) to spawn/take `RockKey`.

- **[ ] 6.5 Rock Lock, Safe Door & Mask Piece #3 cutscene** (`rocklock` → `safedoor` / `CHEST1` + `DragonKey`)
  - *Required for:* `Piece3` + `Mask3` (needed for 8.1 `Snowexit` and 12.1 `temple4/altar`), 2nd `PipeCap1` (`26600, 19289, 4030`, needed for 6.6 `Elevator`), and `DragonKey` (`14952, 35778, 7784`, needed for 7.1 `IceWorld/DragQeen`).
  ```powershell
  .\target\release\kq8r.exe --world Barren --skip-menu --command "move Connor 0 41258 64800 2600 0 0 0",2 --command "give RockKey 1",1 --god
  ```
  *Check:* Use `RockKey` on `roclock.02` (`41258, 66405, 2600`) to open `rockdor1` → solve symbol lock at `safedoor` (`26852, 19295, 3900`) for 2nd `PipeCap1` → open `CHEST1` (`26800, 33500, 3023`) for `Piece3`/`Mask3` (and grab `DragonKey`).

- **[~] 6.6 Vent pipes & steam elevator** (`ventpipe` + `Elevator` → `portal6` → `IceWorld`, elevator trap confirmed live)
  - *Required for:* Entering `IceWorld` (needed for 7.5 `Piece4` and 7.6 `Snowexit`).
  ```powershell
  .\target\release\kq8r.exe --world Barren --skip-menu --command "move Connor 0 12362 34401 3500 0 0 3.14",2 --command "give PipeCap1 1",1 --command "give PipeCap1 1",1 --god
  ```
  *Check:* Cap both pipes → ride elevator to top → step into `portal6` → loads `IceWorld`.

---

## 7. Frozen Reaches (`IceWorld`) (6)

- **[ ] 7.1 Crystal Dragon & Crystal Door** (`DragQeen` → `cryslock`)
  - *Required for:* Opens `crysdor1`–`crysdor6` leading into the Ice Lord fortress (7.2–7.5).
  ```powershell
  .\target\release\kq8r.exe --world IceWorld --skip-menu --command "move Connor 0 334000 326000 23500 0 0 -0.8",2 --command "give DragonKey 1",1 --god
  ```
  *Check:* Use `DragonKey` on Crystal Dragon → cutscene plays → activate `cryslock` (`337244, 322225, 26337`) → crystal doors open.

- **[~] 7.2 Ice Lord & Lucreto grate cutscene** (`iceLucTrap` → `grate`, recently fixed, needs live eye-check)
  - *Required for:* Sets `IceWorld::IceLord::talkedToLucreto = 1`, which enables `grate.cs` to drop `IceShard` (needed for 7.4 `icewater`).
  ```powershell
  .\target\release\kq8r.exe --world IceWorld --skip-menu --command "move Connor 0 270924 499500 36861 0 0 3.14",2 --god --no-ai
  ```
  *Check:* Walk south onto grate → full Lucreto/Icelord/Sentry cutscene completes with no hang or blink, +50,000 XP, control returns → grate drop spawns `IceShard`.

- **[ ] 7.3 Ice Pool lock door** (`ildorlok`)
  - *Required for:* `ildorlok.cs` unlocks `ildoorlf`/`ildoorrt` and executes `loadKQ icewater.kq` (needed for 7.4).
  ```powershell
  .\target\release\kq8r.exe --world IceWorld --skip-menu --command "move Connor 0 270785 486200 31641 0 0 3.14",2 --god --no-ai
  ```
  *Check:* Click `ildorlok` (`270785, 484800, 31641`) → doors open and `icewater` spawns.

- **[ ] 7.4 Ice pool melt & refreeze** (`icewater`)
  - *Required for:* `IceLever` (needed for 7.5 `ilmskdrl` → `lrdchest` → `Piece4`). Uses `IceShard` (7.2), `FlameBow` (from `conStart.cs`) or `FlameSword`, `FireGem` (6.4), and `IceCrossbow` (from `choice.cs` / `orcbow` drops).
  ```powershell
  .\target\release\kq8r.exe --world IceWorld --skip-menu --command "move Connor 0 270785 486200 31410 0 0 3.14",2 --command "give IceShard 1",1 --command "give FireGem 1",1 --command "give IceCrossbow 1",1 --command "loadKQ icewater.kq",1 --god --no-ai
  ```
  *Check:* Use `IceShard`, `FlameBow`/`FlameSword`, `FireGem`, and `IceCrossbow` in sequence on `icewater` → cutscenes complete and Connor receives `IceLever`.

- **[ ] 7.5 Mask vault door & Mask Piece #4 cutscene** (`ilmskdrl` → `lrdchest`)
  - *Required for:* `Piece4` + `Mask4` (needed for 8.1 `Snowexit` and 12.1 `temple4/altar`).
  ```powershell
  .\target\release\kq8r.exe --world IceWorld --skip-menu --command "move Connor 0 274200 498890 31639 0 0 1.57",2 --command "give IceLever 1",1 --command "give Piece3 1",1 --god --no-ai
  ```
  *Check:* Use `IceLever` on `ilmskdrl` → open `lrdchest` (`281109, 499696, 31666`) → cutscene gives `Piece4`/`Mask4`.

- **[ ] 7.6 Exit portal** (`portaltp` → `Snowexit`)
  - *Required for:* Entering `Snowexit` (needed for 8.1 `temple1`).
  ```powershell
  .\target\release\kq8r.exe --world IceWorld --skip-menu --command "move Connor 0 182929 507500 25376 0 0 0",2 --god --no-ai
  ```
  *Check:* Step into portal → loads `Snowexit`.

---

## 8. Snowexit (1)

- **[ ] 8.1 Crystal Pyramid Archon cutscene & portal** (`shpyrmid` → `Archon` → `portal4` → `temple1`)
  - *Required for:* `Archon` checks `Piece3` and `Piece4`; `portal4` plays `w32mdl_1` and transitions to `temple1`.
  ```powershell
  .\target\release\kq8r.exe --world Snowexit --skip-menu --command "move Connor 0 113808 76139 16698 0 0 0",2 --command "give CrystalPyramid 1",1 --command "give Piece3 1",1 --command "give Piece4 1",1
  ```
  *Check:* Use `CrystalPyramid` on `shpyrmid` → Archon cutscene plays → walk north into `portal4` (`113521, 84835, 15870`) → `w32mdl_1` movie plays and loads `temple1`.

---

## 9. Realm of the Sun — Temple 1 (`temple1`) (3)

- **[ ] 9.1 Archon entrance & Truth Key** (`archon` + `bst2key`/`truthkey`)
  - *Required for:* `TruthKey` (needed for 9.2 `door01a` → `swordget` → `MarbleTablet1`).
  ```powershell
  .\target\release\kq8r.exe --world temple1 --skip-menu --command "give MarbleTablet0 1",1 --god
  ```
  *Check:* Archon opens `door02a/b`; cross invisible bridge to reveal/collect `truthkey` (`86098, 107378, 6019`).

- **[ ] 9.2 Truth Door & Temple Sword / Marble Tablet #1 cutscene** (`door01a` → `swordget`)
  - *Required for:* `TempleSword` (for 12.1 `LucEnd`) and `MarbleTablet1` (needed for 9.3 `exitdr1`).
  ```powershell
  .\target\release\kq8r.exe --world temple1 --skip-menu --command "move Connor 0 104500 76687 6049 0 0 1.57",2 --command "give TruthKey 1",1 --command "give MarbleTablet0 1",1 --god
  ```
  *Check:* Unlock `door01a` → take Temple Sword → 3P→FP→3P tablet cutscene gives `TempleSword` and `MarbleTablet1`.

- **[ ] 9.3 Temple 1 exit door** (`exitdr1` → `temple2`)
  - *Required for:* Entering `temple2` (needed for 10.1 `MarbleTablet2` and 10.2 `Piece5`).
  ```powershell
  .\target\release\kq8r.exe --world temple1 --skip-menu --command "move Connor 0 62290 113100 5560 0 0 2.68",2 --command "give MarbleTablet1 1",1
  ```
  *Check:* Use `MarbleTablet1` on `exitdr1` → doors open → enter portal to `temple2`.

---

## 10. Realm of the Sun — Temple 2 (`temple2`) (3)

- **[ ] 10.1 Push book → Light Key, Light Door & Temple Armor** (`pushbook`/`pushbk2` → `litekey` → `door01a` → `armorget`)
  - *Required for:* `MarbleTablet2` (needed for 10.3 `exitdr1`) and `TempleArmor`.
  ```powershell
  .\target\release\kq8r.exe --world temple2 --skip-menu --command "move Connor 0 121200 70510 6750 0 0 1.57",2 --command "give MarbleTablet1 1",1 --god
  ```
  *Check:* Push book → `LightKey` spawns → unlock `door01a` (`100017, 97011, 6555`) → take Temple Armor → cutscene equips `TempleArmor` and gives `MarbleTablet2`.

- **[ ] 10.2 Mask Piece #5 cutscene** (`masktrap` / `gldchest`)
  - *Required for:* `Piece5` + `Mask5` (needed for 12.1 `temple4/altar`).
  ```powershell
  .\target\release\kq8r.exe --world temple2 --skip-menu --command "move Connor 0 88670 86324 4769 0 0 -1.57",2 --god
  ```
  *Check:* Walk west toward chest → 7-camera cutscene plays → receive `Piece5`/`Mask5`, control returns.

- **[ ] 10.3 Temple 2 exit door** (`exitdr1` → `temple3`)
  - *Required for:* Entering `temple3` (needed for 11.2 `MarbleTablet3`).
  ```powershell
  .\target\release\kq8r.exe --world temple2 --skip-menu --command "move Connor 0 90250 111650 6075 0 0 2.5",2 --command "give MarbleTablet2 1",1
  ```
  *Check:* Use `MarbleTablet2` on `exitdr1` → doors open → enter portal to `temple3`.

---

## 11. Realm of the Sun — Temple 3 (`temple3`) (3)

- **[ ] 11.1 Hall of Order tile puzzle & Order Key** (`order01`–`order09` → `door03a/b`)
  - *Required for:* `OrderKey` (needed for 11.2 `door01a` → `grailget`).
  ```powershell
  .\target\release\kq8r.exe --world temple3 --skip-menu --command "move Connor 0 100000 128000 4000 0 0 0",2 --god
  ```
  *Check:* Solve the 3×3 floor puzzle → `door03a/b` open → pick up `OrderKey` (`100000, 140830, 5100`).

- **[ ] 11.2 Order Door & Grail / Marble Tablet #3 cutscene** (`door01a` → `grailget`)
  - *Required for:* `MarbleTablet3` (needed for 11.3 `exitdr1`).
  ```powershell
  .\target\release\kq8r.exe --world temple3 --skip-menu --command "move Connor 0 132000 100000 3030 0 0 1.57",2 --command "give OrderKey 1",1 --command "give MarbleTablet2 1",1 --god
  ```
  *Check:* Unlock `door01a` → take `grail` (`137391, 100000, 4250`) → cutscene gives `Grail` and `MarbleTablet3`.

- **[ ] 11.3 Temple 3 exit door** (`exitdr1` → `temple4`)
  - *Required for:* Entering `temple4` (needed for 12.1 finale).
  ```powershell
  .\target\release\kq8r.exe --world temple3 --skip-menu --command "move Connor 0 98940 86180 3650 0 0 2.2",2 --command "give MarbleTablet3 1",1
  ```
  *Check:* Use `MarbleTablet3` on `exitdr1` → doors open → enter portal to `temple4`.

---

## 12. Realm of the Sun — Finale (`temple4`) (1)

- **[ ] 12.1 Lucreto final boss, Mask assembly & ending credits** (`vortrap` → `lucfight` → `altar`)
  - *Required for:* Completing the game (`altar.cs` requires `Piece1`–`Piece5`; triggers `W32ndg_1` and Credits).
  ```powershell
  .\target\release\kq8r.exe --world temple4 --skip-menu --command "give Piece1 1",1 --command "give Piece2 1",1 --command "give Piece3 1",1 --command "give Piece4 1",1 --command "give Piece5 1",1 --command "give TempleSword 1",1 --command "give TempleArmor 1",1 --god
  ```
  *Check:* Walk forward for Lucreto's entrance → defeat Lucreto with `TempleSword` → click `altar` with a Mask Piece → all 5 pieces assemble → ending movie (`W32ndg_1`) and Credits run cleanly.
