# OCR benchmark v1 (ticket 01)

These are aggregate numbers only. No screenshot text or file names appear here.

## Setup

- **Machine:** the author's PC: Windows 11 26H2 (build 26300), 12 logical CPU cores.
- **OCR languages:** `en-US` and `ar-SA`, both run on every image.
- **Images:** a random sample of 50 from 5,857 local screenshots, mostly Win+Shift+S snips of a desktop screen.
- **Command:** `lakta bench --sample 50 --seed <1|2> --workers <n,…>` (release build).

## Results

Time per image for one language, with the first worker count of each run:

| Run | Language | Mean | Median | p95 | Text found | Failed |
|---|---|---|---|---|---|---|
| seed 1, 1 worker | en-US | 40 ms | 30 ms | 97 ms | 49/50 | 0 |
| seed 1, 1 worker | ar-SA | 179 ms | 136 ms | 485 ms | 47/50 | 0 |
| seed 2, 4 workers | en-US | 57 ms | 39 ms | 174 ms | 45/50 | 0 |
| seed 2, 4 workers | ar-SA | 214 ms | 172 ms | 746 ms | 44/50 | 0 |

Throughput, counting images fully processed in both languages:

| Workers | Images/s |
|---|---|
| 1 | 4.5 |
| 2 | 8.5 |
| 4 | 14.0–14.1 |
| 6 | 21.4 |
| 8 | 24.6 |

**Image shapes:** 4–10% of sampled images are "long", 4:1 or thinner (2/50 and 5/50). None exceed the engine's 10,000 px maximum.

## Decisions

- **Default backlog worker count:** half the logical CPU cores, capped at 4, at low priority. That's 4 on this PC, about 7 minutes for 5,857 screenshots. It leaves most of the CPU free, and indexing pauses while gaming anyway. Ticket 07 implements this rule.
- **Arabic is about 4× slower than English,** but still fast enough. Running both languages on every image costs about 220 ms per image on one core.
- **The original 30–60 minute estimate was too pessimistic.** The measured figure is about 7 minutes with 4 workers, or 4 with 8.
- **Long screenshots need tiling.** Probes during ticket 01 showed Windows OCR losing text on very thin images, with or without scaling (for example 1080×9000 read "ULTRAWIDE" as "RAWIDE"). With 4–10% of real screenshots being long, splitting them into overlapping tiles before OCR is worth doing. That work is added to ticket 02.

## Accuracy check (pending: the author's call)

The numbers above show text was *found* in 88–98% of images. They don't show the text was *right*. The author checks that locally by comparing a few images against what was read:

```
lakta bench --sample 10 --workers 1 --show-text
```

The output contains real screenshot content: look at it, but don't commit or post it. Go/no-go for Arabic and game screenshots: **pending**.
