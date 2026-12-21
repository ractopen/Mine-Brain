"""Automated unit tests for horizon-mine using mocked HorizonCtlClient."""

import importlib.machinery
import importlib.util
import tempfile
import unittest
from pathlib import Path
from unittest.mock import MagicMock

LOADER = importlib.machinery.SourceFileLoader("horizon_mine", "/home/ryme/.local/bin/horizon-mine")
SPEC = importlib.util.spec_from_loader("horizon_mine", LOADER)
hm = importlib.util.module_from_spec(SPEC)
LOADER.exec_module(hm)


class HorizonMineTests(unittest.TestCase):
    def test_preset_load_save_and_normalize(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp) / "presets.json"
            presets = hm.load_presets(p)
            self.assertIn("iron-exposed", presets)
            presets["custom-gold"] = hm.normalize_preset(
                {
                    "blocks": "gold_ore, deepslate_gold_ore",
                    "auto_eat": {"enabled": False, "eat_below_hunger": 10},
                }
            )
            hm.save_presets(presets, p)
            reloaded = hm.load_presets(p)
            self.assertEqual(reloaded["custom-gold"]["blocks"], ["gold_ore", "deepslate_gold_ore"])
            self.assertFalse(reloaded["custom-gold"]["auto_eat"]["enabled"])
            self.assertEqual(reloaded["custom-gold"]["auto_eat"]["eat_below_hunger"], 10)

    def test_exposed_only_filtering_and_y_range(self) -> None:
        ctl = MagicMock()
        ctl.find_block.return_value = [
            (10, 40, 10, "iron_ore"),   # exposed
            (12, 40, 12, "iron_ore"),   # buried
            (14, 200, 14, "iron_ore"),  # out of Y range
        ]

        def fake_block(x: int, y: int, z: int) -> str:
            if (x, y, z) == (11, 40, 10):
                return "cave_air"
            return "stone"

        ctl.block.side_effect = fake_block
        preset = hm.normalize_preset({"blocks": ["iron_ore"], "mode": "exposed_only", "y_min": -64, "y_max": 128})
        miner = hm.AutoMiner(ctl, "test", preset, log_cb=lambda _: None)
        targets = miner.find_best_targets(0.0, 40.0, 0.0)
        self.assertEqual(targets, [(10, 40, 10, "iron_ore")])

    def test_auto_eat_and_low_hp_emergency(self) -> None:
        ctl = MagicMock()
        # First state: low hunger triggers auto-eat; second state: low HP triggers emergency stop + /home
        ctl.state.side_effect = [
            {"health": 18.0, "food": 10, "position": [0, 64, 0]},
            {"health": 18.0, "food": 10, "position": [0, 64, 0]},
            {"health": 18.0, "food": 10, "position": [0, 64, 0]},
            {"health": 6.0, "food": 18, "position": [0, 64, 0]},
        ]
        ctl.inventory.return_value = {
            "hotbar": [
                {"slot": 0, "item": "iron_pickaxe", "count": 1},
                {"slot": 1, "item": "cooked_beef", "count": 5},
            ],
            "main": [],
        }
        ctl.find_block.return_value = [(2, 64, 0, "iron_ore")]
        ctl.block.return_value = "air"

        preset = hm.normalize_preset(
            {
                "blocks": ["iron_ore"],
                "max_blocks": 5,
                "auto_eat": {"enabled": True, "eat_below_hunger": 14, "foods": ["cooked_beef"]},
                "safety": {"min_hp": 10.0, "emergency_command": "/home"},
            }
        )
        miner = hm.AutoMiner(ctl, "test", preset, log_cb=lambda _: None)
        miner.run()

        ctl.select.assert_any_call("cooked_beef")
        ctl.use_item.assert_called_once_with(hold=1.7)
        ctl.command.assert_called_once_with("/home")
        self.assertGreaterEqual(ctl.stop.call_count, 1)

    def test_lava_skip_and_post_actions_chest(self) -> None:
        ctl = MagicMock()
        ctl.state.return_value = {"health": 20.0, "food": 20, "position": [0, 64, 0]}
        ctl.inventory.return_value = {
            "hotbar": [{"slot": 0, "item": "iron_pickaxe", "count": 1}],
            "main": [],
        }
        ctl.find_block.return_value = [
            (2, 64, 0, "iron_ore"),  # lava adjacent at (3, 64, 0)
            (6, 64, 0, "iron_ore"),  # safe
        ]

        def fake_block(x: int, y: int, z: int) -> str:
            if (x, y, z) == (3, 64, 0):
                return "lava"
            return "air"

        ctl.block.side_effect = fake_block
        ctl.menu.return_value = {
            "slots": [
                {"slot": 27, "stack": {"item": "minecraft:raw_iron", "count": 12}},
                {"slot": 28, "stack": {"item": "minecraft:cobblestone", "count": 32}},
                {"slot": 300, "stack": {"item": "minecraft:raw_iron", "count": 5}},
            ]
        }

        preset = hm.normalize_preset(
            {
                "blocks": ["iron_ore"],
                "max_blocks": 1,
                "post_actions": {"run_command": "/home", "goto_coords": [10, 64, 10], "chest_coords": [12, 64, 10]},
            }
        )
        miner = hm.AutoMiner(ctl, "test", preset, log_cb=lambda _: None)
        miner.run()

        ctl.break_block.assert_called_once_with(6, 64, 0)
        ctl.command.assert_called_once_with("/home")
        ctl.goto.assert_any_call(10, 64, 10, near=1.5, sprint=True)
        ctl.interact.assert_called_once_with(12, 64, 10)
        ctl.click_slot.assert_any_call(27, shift=True)
        ctl.close_screen.assert_called()

    def test_looking_at_parser(self) -> None:
        client = hm.HorizonCtlClient(ctl_bin="/bin/true")
        client.run = MagicMock(return_value={"kind": "block", "pos": [12, 64, -5], "state": "minecraft:chest"})
        self.assertEqual(client.looking_at(), (12, 64, -5, "chest"))
        client.run = MagicMock(return_value={"kind": "none"})
        self.assertIsNone(client.looking_at())
        # Real horizon-ctl nested schema
        client.run = MagicMock(return_value={
            "kind": "block",
            "entity": None,
            "block": {
                "block": "minecraft:oak_leaves",
                "pos": [-371, 69, 726],
                "state": "minecraft:oak_leaves[distance=2,persistent=false,waterlogged=false]",
            },
        })
        self.assertEqual(client.looking_at(), (-371, 69, 726, "oak_leaves"))

    def test_real_horizon_ctl_nested_schemas(self) -> None:
        hp, food, xyz = hm.extract_player_stats(
            {"player": {"health": 17.5, "food": 13, "position": [-398.3, 67.0, 726.7]}}
        )
        self.assertEqual(hp, 17.5)
        self.assertEqual(food, 13)
        self.assertEqual(xyz, (-398.3, 67.0, 726.7))

        client = hm.HorizonCtlClient(ctl_bin="/bin/true")
        client.run = MagicMock(
            return_value={
                "block": "minecraft:oak_log",
                "count": 90,
                "nearest": [{"distance": 10.9, "pos": [-388, 68, 725]}],
            }
        )
        self.assertEqual(client.find_block("oak_log", 32), [(-388, 68, 725, "oak_log")])

    def test_auto_place_bridge_pillar_plug_and_parkour(self) -> None:
        ctl = MagicMock()
        ctl.inventory.return_value = {
            "hotbar": [{"slot": 0, "item": "cobblestone", "count": 32}],
            "main": [],
        }

        preset = hm.normalize_preset({"blocks": ["iron_ore"]})
        miner = hm.AutoMiner(ctl, "test", preset, log_cb=lambda _: None)

        # Bridge gap
        ctl.block.return_value = "air"
        self.assertTrue(miner.try_bridge_step(1, 64, 0))
        ctl.place.assert_called_with(1, 63, 0, item="cobblestone", sneak=True)

        # Pillar up
        ctl.reset_mock()
        ctl.state.side_effect = [
            {"player": {"health": 20.0, "food": 20, "position": [0, 64, 0]}},
            {"player": {"health": 20.0, "food": 20, "position": [0, 66, 0]}},
        ]
        ctl.block.return_value = "air"
        self.assertTrue(miner.try_pillar_up((0, 69, 0)))
        ctl.jump.assert_called_once()
        ctl.place.assert_called_with(0, 64, 0, item="cobblestone")

        # Plug lava
        ctl.reset_mock()
        def lava_side(x: int, y: int, z: int) -> str:
            if (x, y, z) == (5, 64, 0) and ctl.place.call_count == 0:
                return "lava"
            return "stone"
        ctl.block.side_effect = lava_side
        self.assertTrue(miner.try_plug_adjacent_liquids(4, 64, 0))
        ctl.place.assert_called_with(5, 64, 0, item="cobblestone")

        # Auto-parkour across a 2-block gap
        ctl.reset_mock()
        ctl.state.side_effect = None
        ctl.state.return_value = {"player": {"health": 20.0, "food": 20, "position": [0, 64, 0]}}
        def gap_world(x: int, y: int, z: int) -> str:
            if (x, y, z) == (3, 63, 0):
                return "stone"
            return "air"
        ctl.block.side_effect = gap_world
        self.assertTrue(miner.try_parkour_toward((6, 64, 0)))
        ctl.look_at.assert_called_once()
        ctl.move.assert_called_once_with("forward", 0.9, sprint=True, jump=True)

    def test_crop_maturity_and_replant_edge_cases(self) -> None:
        ctl = MagicMock()
        preset = hm.normalize_preset(hm.DEFAULT_PRESETS["crops-replant"])
        miner = hm.AutoMiner(ctl, "crops", preset, log_cb=lambda _: None)

        # Immature wheat (age=4) should be skipped; mature wheat (age=7) allowed
        ctl.block_state.return_value = ("wheat", "minecraft:wheat[age=4]")
        self.assertFalse(miner.is_mature_crop(10, 64, 10, "wheat"))
        ctl.block_state.return_value = ("wheat", "minecraft:wheat[age=7]")
        self.assertTrue(miner.is_mature_crop(10, 64, 10, "wheat"))

        # Replant crop only on farmland and when player isn't standing on target
        ctl.state.return_value = {"player": {"health": 20.0, "food": 20, "position": [0, 64, 0]}}
        ctl.inventory.return_value = {
            "hotbar": [{"slot": 0, "item": "wheat_seeds", "count": 5}],
            "main": [],
        }
        ctl.block.side_effect = ["air", "farmland"]
        miner.try_replant(10, 64, 10, "wheat")
        ctl.place.assert_called_once_with(10, 64, 10, item="wheat_seeds")

        # Sapling replant (using tree-chop preset): upper log (soil=oak_log) must NOT replant; base log (soil=grass_block) MUST replant
        tree_miner = hm.AutoMiner(ctl, "tree", hm.normalize_preset(hm.DEFAULT_PRESETS["tree-chop"]), log_cb=lambda _: None)
        ctl.reset_mock()
        ctl.inventory.return_value = {
            "hotbar": [{"slot": 0, "item": "oak_sapling", "count": 3}],
            "main": [],
        }
        ctl.block.side_effect = ["air", "oak_log"]
        tree_miner.try_replant(10, 68, 10, "oak_log")
        ctl.place.assert_not_called()

        ctl.block.side_effect = ["air", "grass_block"]
        tree_miner.try_replant(10, 67, 10, "oak_log")
        ctl.place.assert_called_once_with(10, 67, 10, item="oak_sapling")

    def test_leaf_clear_on_no_face_and_bottom_up_logs(self) -> None:
        ctl = MagicMock()
        tree_miner = hm.AutoMiner(ctl, "tree", hm.normalize_preset(hm.DEFAULT_PRESETS["tree-chop"]), log_cb=lambda _: None)

        # Bottom-up sort for oak_log within same trunk
        tree_miner.preset["blocks"] = ["oak_log"]
        ctl.find_block.return_value = [
            (10, 70, 10, "oak_log"),
            (10, 67, 10, "oak_log"),
            (10, 68, 10, "oak_log"),
        ]
        ctl.block.return_value = "air"
        targets = tree_miner.find_best_targets(8.0, 67.0, 10.0)
        self.assertEqual([t[1] for t in targets], [67, 68, 70])

        # safe_break_block clears obstructing leaf and retries
        ctl.reset_mock()
        ctl.block.side_effect = lambda x, y, z: "oak_leaves" if (x, y, z) == (10, 69, 10) else "oak_log"
        ctl.break_block.side_effect = [
            hm.CtlError("no face of block [10, 70, 10] is visible from here"),
            {},  # breaking leaf
            {},  # retrying target
        ]
        self.assertTrue(tree_miner.safe_break_block(10, 70, 10))
        self.assertEqual(ctl.break_block.call_count, 3)

    def test_waypoints_and_death_recovery(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            wp_path = Path(tmp) / "waypoints.json"
            hm.upsert_waypoint("Home", 100, 64, -50, "minecraft:overworld", path=wp_path)
            wps = hm.load_waypoints(wp_path)
            self.assertEqual(wps["Home"]["x"], 100)
            self.assertEqual(wps["Home"]["dimension"], "overworld")

        self.assertTrue(hm.is_player_dead({"screen": "death", "player": {"health": 0.0}}))
        self.assertFalse(hm.is_player_dead({"screen": "playing", "player": {"health": 15.0, "death_time": None}}))

        ctl = MagicMock()
        ctl.state.return_value = {"screen": "playing", "player": {"health": 20.0, "death_time": None}}
        ok = hm.run_death_recovery(
            ctl,
            {"enabled": True, "auto_respawn": True, "back_command": ""},
            (120, 64, -30, "overworld"),
            log_cb=lambda _: None,
        )
        self.assertTrue(ok)
        ctl.respawn.assert_called_once_with()
        ctl.goto.assert_called_once_with(120, 64, -30, near=2.0, sprint=True)
        ctl.collect.assert_called_once_with(8)

    def test_auto_inventory_pull_and_auto_sprint(self) -> None:
        ctl = MagicMock()
        preset = hm.normalize_preset({"blocks": ["iron_ore"], "max_blocks": 1})
        miner = hm.AutoMiner(ctl, "test", preset, log_cb=lambda _: None)

        # Pull cooked_mutton from main slot 30 when hotbar has free slot
        inv_with_space = {
            "hotbar": [{"slot": 0, "item": "iron_pickaxe", "count": 1}],
            "main": [{"slot": 30, "item": "cooked_mutton", "count": 4}],
        }
        picked = miner.ensure_item_in_hotbar(["cooked_mutton"], inv_with_space)
        self.assertEqual(picked, "cooked_mutton")
        ctl.open_inventory.assert_called_once()
        ctl.click_slot.assert_called_once_with(30, shift=True)
        ctl.close_screen.assert_called_once()

        # Verify auto_sprint passes sprint=True to goto
        ctl.reset_mock()
        ctl.state.return_value = {"player": {"health": 20.0, "food": 20, "position": [0, 64, 0]}}
        ctl.inventory.return_value = {
            "hotbar": [{"slot": 0, "item": "iron_pickaxe", "count": 1}],
            "main": [],
        }
        ctl.find_block.return_value = [(4, 64, 0, "iron_ore")]
        ctl.block.return_value = "air"
        miner.run()
        ctl.goto.assert_any_call(4, 64, 0, near=2.2, sprint=True)

    def test_reroute_door_and_nonfatal_collect(self) -> None:
        ctl = MagicMock()
        preset = hm.normalize_preset({"blocks": ["iron_ore"], "max_blocks": 1})
        miner = hm.AutoMiner(ctl, "test", preset, log_cb=lambda _: None)

        # goto fails once, door is opened, retry succeeds
        ctl.state.return_value = {"player": {"health": 20.0, "food": 20, "position": [0, 64, 0]}}
        ctl.block.side_effect = lambda x, y, z: "oak_door" if (x, y, z) == (1, 64, 0) else "stone"
        ctl.goto.side_effect = [hm.CtlError("blocked by door"), {}]
        self.assertTrue(miner.goto_with_reroute(4, 64, 0, near=2.2, sprint=True))
        ctl.interact.assert_called_once_with(1, 64, 0)

        # collect() raising CtlError does not crash AutoMiner.run()
        ctl.reset_mock()
        ctl.state.return_value = {"screen": "playing", "player": {"health": 20.0, "food": 20, "position": [0, 64, 0]}}
        ctl.inventory.return_value = {"hotbar": [{"slot": 0, "item": "iron_pickaxe", "count": 1}], "main": []}
        ctl.find_block.return_value = [(4, 64, 0, "iron_ore")]
        ctl.block.side_effect = None
        ctl.block.return_value = "air"
        ctl.goto.side_effect = None
        ctl.collect.side_effect = hm.CtlError("drop out of reach")
        miner.run()
        self.assertEqual(miner.mined_count, 1)

    def test_chest_scan_and_tool_craft(self) -> None:
        ctl = MagicMock()
        preset = hm.normalize_preset({"blocks": ["iron_ore"], "max_blocks": 1})
        miner = hm.AutoMiner(ctl, "test", preset, log_cb=lambda _: None)

        # Chest scan finds iron_pickaxe in container slot 302
        ctl.find_block.side_effect = [[(2, 64, 0, "chest")]]
        ctl.block.return_value = "stone"
        ctl.screen.return_value = {
            "slots": [{"slot": 302, "item": "minecraft:iron_pickaxe", "count": 1}]
        }
        self.assertTrue(miner.scan_chests_for_items(["iron_pickaxe"]))
        ctl.interact.assert_called_with(2, 64, 0)
        ctl.click_slot.assert_called_with(302, shift=True)
        ctl.close_screen.assert_called()

        # Crafting stone_pickaxe when cobblestone + sticks + crafting_table exist
        ctl.reset_mock()
        ctl.find_block.side_effect = [[(3, 64, 0, "crafting_table")]]
        ctl.inventory.return_value = {
            "hotbar": [],
            "main": [
                {"slot": 9, "item": "cobblestone", "count": 3},
                {"slot": 10, "item": "stick", "count": 2},
            ],
        }
        self.assertTrue(miner.try_craft_tool("pickaxe"))
        ctl.click_slot.assert_any_call(200, shift=True)

    def test_stop_terminates_active_subprocess(self) -> None:
        import threading
        import time

        # Use /bin/sleep as a fake slow horizon-ctl subprocess
        client = hm.HorizonCtlClient(ctl_bin="/bin/sleep", timeout=10.0)
        errors: list[Exception] = []

        def run_slow() -> None:
            try:
                client.run("5")
            except Exception as err:
                errors.append(err)

        t = threading.Thread(target=run_slow)
        t.start()
        time.sleep(0.15)
        self.assertEqual(len(client._active_procs), 1)
        client.terminate_active_procs()
        t.join(timeout=2.0)
        self.assertFalse(t.is_alive())
        self.assertEqual(len(client._active_procs), 0)
        self.assertTrue(errors)

    def test_cross_platform_paths_and_chat_commands(self) -> None:
        self.assertEqual(hm.default_config_dir("darwin").parts[-2:], ("Application Support", "horizon-mine"))
        self.assertEqual(hm.default_config_dir("win32").name, "horizon-mine")
        self.assertEqual(hm.default_launcher_dirs("linux")[0].name, "horizon-launcher")

        self.assertEqual(hm.parse_chat_command("<Ract> !mine iron-exposed"), ("mine", "iron-exposed"))
        self.assertEqual(hm.parse_chat_command("[CHAT] !pause"), ("pause", ""))
        self.assertEqual(hm.parse_chat_command("!stop"), ("stop", ""))
        self.assertEqual(hm.parse_chat_command("!wp Home"), ("wp", "Home"))
        self.assertIsNone(hm.parse_chat_command("<Ract> hello world"))

    def test_verify_tree_and_height(self) -> None:
        ctl = MagicMock()
        miner = hm.AutoMiner(ctl, "tree", hm.normalize_preset(hm.DEFAULT_PRESETS["tree-chop"]), log_cb=lambda _: None)

        # House wall log (no leaves) -> returns []
        ctl.block.side_effect = lambda x, y, z: "oak_log" if (x, z) == (5, 5) and 64 <= y <= 67 else "oak_planks"
        self.assertEqual(miner.verify_tree_and_height(5, 65, 5, "oak_log"), [])

        # Real 5-block oak tree with leaves at y=69 -> returns full bottom-up column 64..68
        def real_tree(x: int, y: int, z: int) -> str:
            if (x, z) == (10, 10) and 64 <= y <= 68:
                return "oak_log"
            if (x, y, z) == (10, 69, 10):
                return "oak_leaves"
            return "air"

        ctl.block.side_effect = real_tree
        trunk = miner.verify_tree_and_height(10, 66, 10, "oak_log")
        self.assertEqual([t[1] for t in trunk], [64, 65, 66, 67, 68])

    def test_clear_obstructing_leaf_line_of_sight(self) -> None:
        ctl = MagicMock()
        miner = hm.AutoMiner(ctl, "tree", hm.normalize_preset(hm.DEFAULT_PRESETS["tree-chop"]), log_cb=lambda _: None)

        # Crosshair hits an oak_leaves block in front of target log (10, 70, 10)
        ctl.looking_at.return_value = (10, 70, 9, "oak_leaves")
        self.assertTrue(miner.clear_obstructing_leaf(10, 70, 10))
        ctl.look_at.assert_called_once_with(10.5, 70.5, 10.5)
        ctl.break_block.assert_called_once_with(10, 70, 9)

        # goto_with_reroute handles CtlError cleanly when world closes mid-walk
        ctl.reset_mock()
        ctl.state.return_value = {"player": {"position": [0, 64, 0]}}
        ctl.goto.side_effect = hm.CtlError("no world open (title screen)")
        ctl.looking_at.return_value = None
        ctl.block.side_effect = hm.CtlError("no world open (title screen)")
        self.assertFalse(miner.goto_with_reroute(10, 70, 10))

    def test_auto_fight_and_auto_flee(self) -> None:
        ctl = MagicMock()
        ctl.inventory.return_value = {
            "hotbar": [{"slot": 0, "item": "iron_pickaxe", "count": 1}, {"slot": 1, "item": "iron_sword", "count": 1}],
            "main": [],
        }
        preset = hm.normalize_preset({"blocks": ["iron_ore"], "max_blocks": 1})
        miner = hm.AutoMiner(ctl, "test", preset, log_cb=lambda _: None)

        # Zombie at 4m with full HP -> equips sword and hunts
        ctl.entities.return_value = [{"id": 77, "type": "zombie", "pos": (4.0, 64.0, 0.0), "distance": 4.0}]
        self.assertTrue(miner.handle_combat_and_flee(20.0, 20, 0.0, 64.0, 0.0))
        ctl.select.assert_called_with("iron_sword")
        ctl.hunt.assert_called_once_with(77, timeout=20.0)

        # Creeper within creeper_flee_radius -> sprints away instead of hunting
        ctl.reset_mock()
        ctl.entities.return_value = [{"id": 88, "type": "creeper", "pos": (3.0, 64.0, 0.0), "distance": 3.0}]
        self.assertTrue(miner.handle_combat_and_flee(20.0, 20, 0.0, 64.0, 0.0))
        ctl.hunt.assert_not_called()
        ctl.goto.assert_called()
        _, kwargs = ctl.goto.call_args
        self.assertTrue(kwargs.get("sprint"))

    def test_auto_torch_and_negative_floor_pos(self) -> None:
        self.assertEqual(hm.floor_pos(-10.3, 64.9, -0.1), (-11, 64, -1))
        ctl = MagicMock()
        ctl.light.return_value = (0, 2)
        ctl.inventory.return_value = {
            "hotbar": [{"slot": 0, "item": "torch", "count": 16}],
            "main": [],
        }
        ctl.block.side_effect = lambda x, y, z: "stone" if y < 64 else "air"
        miner = hm.AutoMiner(ctl, "test", hm.normalize_preset({"blocks": ["iron_ore"]}), log_cb=lambda _: None)
        miner.try_auto_torch(-10.3, 64.0, -0.1)
        ctl.place.assert_called_once_with(-11, 64, -1, item="torch")

    def test_tool_reselected_after_plug_and_tunnel_sprint(self) -> None:
        ctl = MagicMock()
        ctl.state.return_value = {"player": {"health": 20.0, "food": 20, "position": [0.5, 64.0, 0.5]}}
        ctl.inventory.return_value = {
            "hotbar": [
                {"slot": 0, "item": "iron_pickaxe", "count": 1},
                {"slot": 1, "item": "cobblestone", "count": 32},
            ],
            "main": [],
        }
        ctl.entities.return_value = []
        ctl.light.return_value = (15, 15)
        ctl.find_block.return_value = [(2, 64, 0, "iron_ore")]

        plugged: set[tuple[int, int, int]] = set()
        ctl.place.side_effect = lambda x, y, z, **_kw: plugged.add((x, y, z)) or {"ok": True}

        def blk(x: int, y: int, z: int) -> str:
            if (x, y, z) in plugged:
                return "cobblestone"
            if (x, y, z) == (2, 64, 1):
                return "lava"
            if (x, y, z) == (2, 64, 0):
                return "iron_ore"
            if (x, y, z) == (3, 64, 0):
                return "air"
            return "stone"

        ctl.block.side_effect = blk
        preset = hm.normalize_preset({"blocks": ["iron_ore"], "max_blocks": 1})
        miner = hm.AutoMiner(ctl, "test", preset, log_cb=lambda _: None)
        miner.run()
        ctl.place.assert_called_with(2, 64, 1, item="cobblestone")
        # Pickaxe must be re-selected after placing cobblestone before breaking
        self.assertEqual(ctl.select.call_args_list[-1], (("iron_pickaxe",),))
        ctl.break_block.assert_called_once_with(2, 64, 0)

    def test_gtk4_gui_smoke(self) -> None:
        if not hm.gtk4_available():
            self.skipTest("GTK4/Libadwaita not available")
        import gi
        gi.require_version("Gtk", "4.0")
        gi.require_version("Adw", "1")
        from gi.repository import Adw

        gui_path = Path(__file__).resolve().parents[1] / "bin" / "horizon-mine-gui"
        loader = importlib.machinery.SourceFileLoader("horizon_mine_gui_test", str(gui_path))
        spec = importlib.util.spec_from_loader("horizon_mine_gui_test", loader)
        gui_mod = importlib.util.module_from_spec(spec)
        loader.exec_module(gui_mod)

        app = Adw.Application(application_id="dev.ryme.HorizonMineTest")
        win = gui_mod.HorizonMineWindow(app, headless_test=True)
        cfg = win.read_form_to_preset()
        self.assertIn("combat", cfg)
        self.assertIn("lighting", cfg)
        win.destroy()

    def test_deformed_tree_bfs_and_optimized_scan_and_collect(self) -> None:
        ctl = MagicMock()
        miner = hm.AutoMiner(ctl, "tree", hm.normalize_preset(hm.DEFAULT_PRESETS["tree-chop"]), log_cb=lambda _: None)

        # Deformed/crooked acacia-style tree: trunk bends diagonally + branch + leaves at top
        tree_blocks = {
            (10, 64, 10): "acacia_log",
            (10, 65, 10): "acacia_log",
            (11, 66, 10): "acacia_log",
            (12, 67, 11): "acacia_log",
            (12, 68, 11): "acacia_leaves",
        }
        ctl.block.side_effect = lambda x, y, z: tree_blocks.get((x, y, z), "air")
        trunk = miner.verify_tree_and_height(10, 64, 10, "acacia_log")
        self.assertEqual(len(trunk), 4)
        self.assertEqual([t[:3] for t in trunk], [(10, 64, 10), (10, 65, 10), (11, 66, 10), (12, 67, 11)])

        # Early-stop target scan: 10 candidates, limit=2 -> stops without scanning all 10
        ctl.reset_mock()
        ctl.find_block.return_value = [(i * 3, 64, 0, "iron_ore") for i in range(1, 11)]
        ctl.block.return_value = "air"
        ore_miner = hm.AutoMiner(ctl, "ore", hm.normalize_preset({"blocks": ["iron_ore"]}), log_cb=lambda _: None)
        found = ore_miner.find_best_targets(0.0, 64.0, 0.0, limit=2)
        self.assertEqual(len(found), 2)
        self.assertLessEqual(ctl.block.call_count, 2)

        # Smart drop collection: skips collect when no item entities, collects with radius=14 when items exist
        ctl.reset_mock()
        ctl.entities.return_value = []
        ore_miner._collect_fallen_drops(radius=14)
        ctl.collect.assert_not_called()

        ctl.entities.return_value = [{"id": 5, "type": "item", "pos": (2.0, 60.0, 0.0)}]
        ore_miner._collect_fallen_drops(radius=14)
        ctl.collect.assert_called_once_with(14)

    def test_mc26_edge_cases_creaking_stems_copper_and_nether_trees(self) -> None:
        ctl = MagicMock()
        miner = hm.AutoMiner(ctl, "test", hm.normalize_preset({"blocks": ["sugar_cane"]}), log_cb=lambda _: None)

        # Creaking / Warden must trigger flee, never hunt
        ctl.entities.return_value = [{"id": 99, "type": "creaking", "pos": (5.0, 64.0, 0.0), "distance": 5.0}]
        self.assertTrue(miner.handle_combat_and_flee(20.0, 20, 0.0, 64.0, 0.0))
        ctl.hunt.assert_not_called()
        ctl.goto.assert_called()

        # Sugar cane / bamboo: skip bottom root block, harvest upper blocks
        ctl.reset_mock()
        ctl.block.side_effect = lambda x, y, z: "sand" if y < 64 else ("sugar_cane" if y in (64, 65) else "air")
        self.assertFalse(miner.is_mature_crop(0, 64, 0, "sugar_cane"))
        self.assertTrue(miner.is_mature_crop(0, 65, 0, "sugar_cane"))

        # Copper pickaxe recognized in tool tiers
        inv = {"hotbar": [{"slot": 0, "item": "copper_pickaxe", "count": 1}], "main": []}
        self.assertEqual(miner.pick_tool_in_hotbar(inv), "copper_pickaxe")

        # Nether tree (crimson_stem + nether_wart_block) verified
        nether_blocks = {(0, 64, 0): "crimson_stem", (0, 65, 0): "crimson_stem", (0, 66, 0): "nether_wart_block"}
        ctl.block.side_effect = lambda x, y, z: nether_blocks.get((x, y, z), "air")
        trunk = miner.verify_tree_and_height(0, 64, 0, "crimson_stem")
        self.assertEqual(len(trunk), 2)

    def test_elevated_log_walks_under_trunk_instead_of_breaking_leaves_afar(self) -> None:
        ctl = MagicMock()
        ctl.state.return_value = {"player": {"health": 20.0, "food": 20, "position": [6.5, 64.0, 10.5]}}

        # Direct goto to elevated canopy log (10, 68, 10) fails, ground-level goto (10, 64, 10) succeeds
        def goto_side_effect(x: int, y: int, z: int, **_kw: object) -> dict[str, object]:
            if y == 68:
                raise hm.CtlError("no path to elevated block")
            return {"arrived": True}

        ctl.goto.side_effect = goto_side_effect
        miner = hm.AutoMiner(ctl, "tree", hm.normalize_preset(hm.DEFAULT_PRESETS["tree-chop"]), log_cb=lambda _: None)
        self.assertTrue(miner.goto_with_reroute(10, 68, 10, near=1.5, sprint=True))
        ctl.goto.assert_any_call(10, 64, 10, near=1.5, sprint=True)
        ctl.break_block.assert_not_called()

    def test_baritone_toolset_avoid_breaking_vein_and_item_fallback(self) -> None:
        ctl = MagicMock()
        ctl.state.return_value = {"player": {"health": 20.0, "food": 20, "position": [0.5, 64.0, 0.5]}}
        ctl.inventory.return_value = {
            "hotbar": [
                {"slot": 0, "item": "iron_pickaxe", "count": 1},
                {"slot": 1, "item": "iron_shovel", "count": 1},
                {"slot": 2, "item": "iron_axe", "count": 1},
                {"slot": 3, "item": "shears", "count": 1},
            ],
            "main": [],
        }
        miner = hm.AutoMiner(ctl, "ore", hm.normalize_preset({"blocks": ["iron_ore"]}), log_cb=lambda _: None)

        # ToolSet picks shovel for dirt, axe for oak_log, shears for oak_leaves
        self.assertEqual(miner.select_best_tool_for_block("dirt"), "iron_shovel")
        self.assertEqual(miner.select_best_tool_for_block("oak_log"), "iron_axe")
        self.assertEqual(miner.select_best_tool_for_block("oak_leaves"), "shears")

        # avoidBreaking refuses to break support block under feet (0, 63, 0) over air (0, 62, 0)
        ctl.block.side_effect = lambda x, y, z: "air" if (x, y, z) == (0, 62, 0) else "stone"
        self.assertFalse(miner.is_safe_to_break(0, 63, 0))

        # Vein continuation queues adjacent iron_ore
        ctl.block.side_effect = lambda x, y, z: "iron_ore" if (x, y, z) == (3, 64, 0) else "stone"
        miner._enqueue_vein_neighbors(2, 64, 0, "iron_ore")
        self.assertEqual(miner._active_vein_queue, [(3, 64, 0, "iron_ore")])

        # Item-entity fallback walks directly to remaining item if collect() left it on the ground
        ctl.reset_mock()
        ctl.entities.side_effect = [
            [{"id": 10, "type": "item", "pos": (4.2, 63.0, -2.5)}],
            [{"id": 10, "type": "item", "pos": (4.2, 63.0, -2.5)}],
        ]
        miner._collect_fallen_drops(radius=14)
        ctl.goto.assert_called_once_with(4, 63, -3, near=0.8, sprint=True)

    def test_smooth_human_look_interpolates_camera(self) -> None:
        ctl = MagicMock()
        miner = hm.AutoMiner(ctl, "ore", hm.normalize_preset({"blocks": ["iron_ore"]}), log_cb=lambda _: None)
        state = {"player": {"health": 20.0, "food": 20, "position": [0.5, 64.0, 0.5], "yaw": 0.0, "pitch": 0.0}}
        miner.smooth_look_at(5.5, 65.5, 0.5, state=state)
        self.assertEqual(ctl.look.call_count, 3)
        # Final step faces east (-X/+X -> yaw -90 for +X)
        final_yaw, _final_pitch = ctl.look.call_args_list[-1][0]
        self.assertAlmostEqual(final_yaw, -90.0, places=1)

    def test_altoclef_gear_equip_organize_water_and_cache(self) -> None:
        ctl = MagicMock()
        ctl.inventory.return_value = {
            "armor": [{"slot": 500, "item": None}, {"slot": 501, "item": None}, {"slot": 502, "item": None}, {"slot": 503, "item": None}],
            "offhand": {"slot": 504, "item": None},
            "hotbar": [{"slot": 0, "item": "cobblestone", "count": 16}, {"slot": 8, "item": "iron_sword", "count": 1}],
            "main": [
                {"slot": 10, "item": "iron_helmet", "count": 1},
                {"slot": 11, "item": "shield", "count": 1},
                {"slot": 12, "item": "torch", "count": 8},
                {"slot": 13, "item": "torch", "count": 4},
            ],
        }
        miner = hm.AutoMiner(ctl, "ore", hm.normalize_preset(hm.DEFAULT_PRESETS["diamond-xray"]), log_cb=lambda _: None)

        # Auto-equip armor & shield
        equipped = miner.auto_equip_gear(ctl.inventory.return_value)
        self.assertEqual(equipped, ["iron_helmet", "shield"])

        # Organize inventory moves sword/torch/blocks + merges partial torch stacks
        moves = miner.organize_inventory()
        self.assertGreaterEqual(moves, 2)

        # Water extinguish when standing in fire
        ctl.reset_mock()
        ctl.block.return_value = "fire"
        ctl.inventory.return_value = {"hotbar": [{"slot": 7, "item": "water_bucket", "count": 1}], "main": []}
        self.assertTrue(miner.try_water_extinguish(0.5, 64.0, 0.5))
        ctl.place.assert_any_call(0, 64, 0, item="water_bucket")
        ctl.place.assert_any_call(0, 64, 0, item="bucket")

        # Chunk block cache avoids duplicate ctl.block calls
        ctl.reset_mock()
        ctl.block.return_value = "stone"
        self.assertEqual(miner._get_block_cached(1, 64, 1), "stone")
        self.assertEqual(miner._get_block_cached(1, 64, 1), "stone")
        ctl.block.assert_called_once_with(1, 64, 1)

    def test_smart_tool_craft_cost_benefit_and_tier_check(self) -> None:
        ctl = MagicMock()
        iron_miner = hm.AutoMiner(ctl, "iron", hm.normalize_preset({"blocks": ["iron_ore"], "tool_type": "pickaxe"}), log_cb=lambda _: None)
        self.assertFalse(iron_miner._needs_iron_tier())
        # Don't waste time crafting a shovel for 1 incidental dirt block; do craft for >=8 or for pickaxe
        self.assertFalse(iron_miner.should_craft_tool("shovel", remaining_blocks=1))
        self.assertTrue(iron_miner.should_craft_tool("shovel", remaining_blocks=10))
        self.assertTrue(iron_miner.should_craft_tool("pickaxe", remaining_blocks=1))

        # Diamond preset requires iron+ tier
        dia_miner = hm.AutoMiner(ctl, "dia", hm.normalize_preset(hm.DEFAULT_PRESETS["diamond-xray"]), log_cb=lambda _: None)
        self.assertTrue(dia_miner._needs_iron_tier())

        # Durability awareness: prefers healthy stone_pickaxe over nearly-broken iron_pickaxe (2 uses left)
        inv = {
            "hotbar": [
                {"slot": 0, "item": "iron_pickaxe", "count": 1, "damage": 248},
                {"slot": 1, "item": "stone_pickaxe", "count": 1, "damage": 10},
            ],
            "main": [],
        }
        self.assertEqual(iron_miner.pick_tool_in_hotbar(inv), "stone_pickaxe")


if __name__ == "__main__":
    unittest.main(verbosity=2)
