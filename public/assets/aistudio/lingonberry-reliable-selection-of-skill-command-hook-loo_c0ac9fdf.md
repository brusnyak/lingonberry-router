# Lingonberry: reliable selection of skill, command, hook, loop

Repo: ~/Developer/lingonberry-router (Rust, core/). It had uncommitted changes on 2 Dec; check git status first.

## Baseline (2 Dec)

`python3 -I ~/memory-vault/scripts/skill_router_eval.py` (16 tasks, agent-written labels)

*   `lingonberry-core skills search`: top1 7, top3 9, top5 10, 0.03 s.
    
*   `~/.agent-skills/router/router.py find`: top1 10, top3 13, 1.73 s.
    
*   Natural sentences often return nothing; keyword queries rank well.
    

## Work, in order, each with its gate

1.  Query shaping: strip stopwords, OR the terms, weight name > description. Gate: top3 >= 14/16.
    
2.  Eval first-class: move the 16 cases into repo tests; add 30 from real prompts, labelled by the owner, plus 10 "no skill needed". Gate: top3 >= 90%, false suggestion on no-skill cases <= 2/10.
    
3.  Aliases per skill in owner words (prove it -> reproduce; tear apart -> roast; native Slovak -> slovak-writing).
    
4.  One index with kind = skill | command | hook | loop | agent. Index metadata only.
    
5.  `brief "<task>"`: at most 3 hits (name, one line, path, why), under 1.5 KB; empty below a score floor.
    
6.  Optional rerank with a free model only when top scores are close; hard timeout 2 s; fall back to lexical.
    
7.  Log suggested vs actually read; weekly misses go into the eval set.
    
8.  Wire one UserPromptSubmit hook that prints `brief`; retire rule and skill body pushes in ~/.claude/hooks/intake\_hook.py.
    
9.  Remove "NEVER spawn internal subagents" in core/src/agents.rs (about lines 1219 and 1331), else self-config restores it.
    
10.  Make it harness-neutral: take the skill roots as config, so ~/.claude and ~/.claude-lifeos both index.
     

## Rules

*   Karpathy light: no daemon or database added beyond what exists.
    
*   No Claude calls from the router without the owner's yes.
    
*   Done = eval output pasted with exit code.