<!-- Generated from example-games.json by `pack-docs render`. Do not edit by hand. -->

# Example games catalog

## Example games

| Game | Title | Genre | What it shows |
| --- | --- | --- | --- |
| <a id="game-ashen-stair"></a>[`ashen-stair`](../examples/games/ashen-stair/) | The Ashen Stair | roguelike hub (Hades-like) | the run boundary and `prev.run.*`, engine-owned state and reserved relations, reward kinds, a season, per-NPC send-offs with `for=` |
| <a id="game-drowned-crown"></a>[`drowned-crown`](../examples/games/drowned-crown/) | The Drowned Crown | roguelike (Hades-like) | run and user tiers, a permanent ending (`terminal: { when, persists: true }`), beat ladders on the hub visit, occasion payloads |
| <a id="game-ember-road"></a>[`ember-road`](../examples/games/ember-road/) | Ember Road | party RPG chapter | companion approval and faction reputation, a day clock of nights on the road, a `::check` dice bridge, battle payloads |
| <a id="game-harbor"></a>[`harbor`](../examples/games/harbor/) | Harbor Days | live-ops life sim | a finite clock with a week, a festival season, spend periods, `spentBy` beside `once:`, directive effects, per-villager birthdays |
| <a id="game-hollow-ward"></a>[`hollow-ward`](../examples/games/hollow-ward/) | Hollow Ward | survival horror / escape | rules as the door graph with `raisedWhen:`, blocking bridges, entries, terminal fates, a large test suite |
| <a id="game-lamplight"></a>[`lamplight`](../examples/games/lamplight/) | Lamplight | detective mystery / time loop | facts and stratified Datalog rules, user-tier evidence surviving each loop, a casebook `series:`, quests from sub-quests |
| <a id="game-lantern-academy"></a>[`lantern-academy`](../examples/games/lantern-academy/) | Lantern Academy | otome / dating sim with NG+ | route locks as rules, `raiseAtStart: true`, user-tier `cleared` facts across terms, date and exam bridges |
| <a id="game-ledger"></a>[`ledger`](../examples/games/ledger/) | The Lighthouse Keeper's Ledger | interactive fiction (Ink port) | Ink mapped to Lute: a hub with `<return>`, visit counters, `terminal:` as `-> END`; the Ink source beside it |
| <a id="game-lighthouse-keeper"></a>[`lighthouse-keeper`](../examples/games/lighthouse-keeper/) | Skerry Rock | deduction mystery (Obra Dinn-like) | stratified rules with `excludes:`, conclusions derived rather than asserted, a clock with `raiseAtStart`, an inquest chapter chain |
| <a id="game-monster-league"></a>[`monster-league`](../examples/games/monster-league/) | Monster League | creature-collector RPG | scale: five writers, per-area schemas, 18 occasions, 151 species as facts, a template used ~160 times, `sharedName: true` |
| <a id="game-seven-days"></a>[`seven-days`](../examples/games/seven-days/) | Seven Days in Marrow Bay | day-clock visual novel | deadlines as clock positions, a derived timetable relation, `newRun` and `prev.run.*`, three terminal endings |
| <a id="game-starfall-gacha"></a>[`starfall-gacha`](../examples/games/starfall-gacha/) | Starfall | live-service gacha (story layer) | three seasons with reruns, the content calendar as defs, rarity sub-kinds, summon payloads, `share=` |
| <a id="game-summer-station"></a>[`summer-station`](../examples/games/summer-station/) | Summer Station | visual novel / dating sim on a clock | schedules as rules, a `select: sequence` routine plus events, a storm season, sub-kinds with `per:` state |
| <a id="game-tea-hollin"></a>[`tea-hollin`](../examples/games/tea-hollin/) | Tea at Hollin Street | cozy mystery | the smallest: one chapter chain, a branch and a hub, a one-day clock, a quest with a deadline |
