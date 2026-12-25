//! Usage text.

pub fn print_usage() {
    eprintln!(
        "minebrain (horizon-mine-rs): 4-Layer Autonomous Minecraft Game-AI (MC 26.3)\n\
         Usage (global flags: --mc-version 26.3|1.21.11, --backend socket|cli|mcp|native, --no-hacks):\n\
         \tminebrain status\n\
         \tminebrain organize\n\
         \tminebrain watch [seconds]\n\
         \tminebrain dry-run <preset>\n\
         \tminebrain mine <preset> [max_blocks]\n\
         \tminebrain baritone [--prefix /b|#] <baritone args...>\n\
         \tminebrain bmine <target_count> <inv_item1,item2,...> <block1> [block2...]\n\
         \tminebrain bgoto <x> <y> <z>\n\
         \tminebrain craft <recipe>\n\
         \tminebrain smelt <item> [wait_seconds]\n\
         \tminebrain stash [medium|high|extreme] [label]\n\
         \tminebrain withdraw <item> [count]\n\
         \tminebrain chests\n\
         \tminebrain tasks\n\
         \tminebrain task <name>\n\
         \tminebrain run-task <id> [--no-cheat]\n\
         \tminebrain run-chain [start_id] [--no-cheat]\n\
         \tminebrain goap <goal> [count]\n\
         \tminebrain log [count]\n\
         \tminebrain dragon-plan\n\
         \tminebrain dragon-run [--prefix /b|#] [--no-cheat] [--dry-run]\n\
         \tminebrain bench [calls]\n\
         \tminebrain deaths [count]\n\
         \tminebrain mcp status | mcp tool <name> [json_args]\n\
         Presets: iron-exposed, iron-xray, coal-exposed, diamond-xray"
    );
}
