# Goes on with the trickle comparison: 12 sessions of about 75 s, old and new turn about; appends to trickle2.jsonl.
cd C:/Users/kimsunzun/AppData/Local/Temp/claude/s/186394246258/scratchpad/coder84/live
for x in "old 3" "new 3" "new 4" "old 4" "old 5" "new 5" "new 6" "old 6" "old 7" "new 7" "new 8" "old 8"; do set -- $x; node trickle2.mjs $1 e$2 trickle >> trickle2.jsonl 2>&1; done
