# bench — calibration ladder

Measures **how strong torte is, in Elo**, by playing it as a gauntlet against a
fixed set of open-source engines with known [CCRL](https://computerchess.org.uk/ccrl/)
ratings. (For *"is feature X worth keeping?"* — an engine-vs-itself A/B question —
use `./sprt.sh <new> <base>` instead — it plays until the result is statistically decided.)

## Layout

| Path | Tracked? | What |
|------|----------|------|
| `run-ladder.sh` | yes | the runner |
| `README.md`, `.gitignore` | yes | this + ignore rules |
| `fastchess` | no | tournament manager binary |
| `engines/` | no | opponent binaries |
| `books/noob_3moves.epd` | no | opening book (150k 3-move positions) |
| `*-src/` | no | upstream source trees |
| `results/` | no | per-run PGN + log, timestamped |

Everything untracked is reproducible from the bootstrap steps below — that's why
it's gitignored rather than committed (binaries are platform-specific and large;
Stockfish alone is ~110 MB).

## Bootstrap (one-time)

Run from `bench/`. Needs `g++`, `make`, `git`, `curl`, `unzip`.

```sh
# fastchess (tournament manager)
git clone --depth 1 https://github.com/Disservin/fastchess.git fastchess-src
make -C fastchess-src -j"$(nproc)" && cp fastchess-src/fastchess ./fastchess

# opponents
mkdir -p engines
git clone --depth 1 https://github.com/rofl0r/sungorus.git sungorus-src
make -C sungorus-src && cp sungorus-src/sungorus engines/sungorus

# Vice: DOES NOT BUILD on modern glibc (tried 2026-10-04). Its bundled
# tinycthread is a C11-threads shim that collides with glibc's native
# <threads.h>; upstream's `#define once_flag pthread_once_t` is a macro, so it
# rewrites glibc's own typedef into a conflicting one, and past that mtx_t /
# cnd_t / mtx_init all clash too. Use Stockfish at a capped UCI_Elo instead as
# the near-strength sparring partner (below).

# Stockfish 18 — pick the build matching your CPU (bmi2 here; see release page)
curl -sSL -o sf.tar https://github.com/official-stockfish/Stockfish/releases/download/sf_18/stockfish-ubuntu-x86-64-bmi2.tar
tar xf sf.tar && cp stockfish/stockfish-ubuntu-x86-64-bmi2 engines/stockfish-bin && rm -rf sf.tar stockfish

# opening book
mkdir -p books
curl -sSL -o b.zip https://github.com/official-stockfish/books/raw/master/noob_3moves.epd.zip
unzip -o b.zip -d books && rm b.zip
```

torte itself: `cargo build --release` from the repo root.

## Running

```sh
./run-ladder.sh                 # full ladder: 100 rounds (200 games) per opponent
ROUNDS=20 ./run-ladder.sh       # quick smoke run
TC=20+0.2 ./run-ladder.sh       # gentler time control
OPP=sungorus ./run-ladder.sh    # single opponent
```

fastchess prints a results table with the **Elo difference** of torte vs each
opponent (with error bars). PGN and full log land in `results/`.

## Reading the result

**Last measured (2026-09-09):** vs Sungorus 1.4, 200 games at 10+0.1 —
**Elo −397 ± 81** (9.25%), no forfeits. Puts torte around **1600**. The
matched run with the two newest eval/search toggles off reads −387 ± 65, i.e.
statistically the same.

**Use 200 games, not 50.** The first run of this ladder was 50 games and
returned −478 ± 219; a 50-game run of the *newer* build returned −263 ± 114.
Both were noise — the 200-game runs put the two builds within 10 Elo of each
other. At 50 games the error bar is wider than most effects worth measuring,
so a 50-game run can only tell you "roughly what class of engine is this",
never "did my change help". See `docs/log.md`.

torte's estimated Elo ≈ **opponent's CCRL Elo + torte's reported diff**, averaged
across opponents whose diff is small (a ±400 blowout barely constrains the
estimate). Approximate CCRL Blitz anchors — **treat as soft**, verify against the
current CCRL list:

| Opponent | ~CCRL Blitz |
|----------|-------------|
| Sungorus 1.4 | ~2000 | the anchor — the only figure to quote as a rating |
| Vice 1.1 | — | unbuildable on modern glibc, see above |
| SF18 `UCI_Elo=2500` | **~2000**, measured | the one anchored point on the dial: a **direct 200-game match vs Sungorus 1.4** reads −12.2 ± 46.6 (48.25%), i.e. the two are the same strength (2026-11-22). Still near 50% vs torte (53.75%, re-calibrated 2026-11-22, up from 49.38% on 10-05) — **use this for A/B work** |
| SF18 `UCI_Elo=2700/2900` | **not a rating** | torte scores 35.0% / 10.0% (2026-11-22). Too lopsided for A/B; a nearer-even partner than 2500 means 2550/2600 |
| SF18 `UCI_Elo=1800/2100/2300` | **not a rating** | torte scored 81.9% / 75.6% / 66.9% on 2026-10-05, when it was ~190 Elo weaker. The dial plays ~500 pts below its label and is **non-linear and steepening**: 1800→2300 bought ~140 real Elo for 500 nominal, 2500→2700 buys 134 for 200, 2700→2900 buys 274 for 200 |
| SF18 @ UCI_Elo 1500 / 1800 / 2100 | self-reported; poorly calibrated at the low end — use as a *relative* bracket, not an anchor |

## Caveats

- **Time losses.** No longer a concern: mid-search abort landed in 823b447, and
  a 50-game run at 10+0.1 on 2026-09-07 recorded *zero* time forfeits. Still
  worth grepping the log for `time forfeit` / `loses on time` after a run at a
  faster TC than 10+0.1.
- SF's `UCI_Elo` is convenient but its low-end calibration is widely considered
  unreliable — lean on Sungorus for the actual anchor (Vice is unbuildable).
  SF at a capped `UCI_Elo` is the *relative* sparring partner: pick the setting
  where torte scores near 50%, because that is where each game carries the most
  information. Never quote an SF-derived figure as an absolute Elo.
- One opening book, `order=random` — fine for absolute strength. Same opening is
  played once from each side (`-games 2 -repeat`) to cancel book bias.
- Adjudication is on (`-draw`, `-resign`) to skip dead games; loosen it in the
  script if you suspect it's mis-calling positions torte would actually win.
