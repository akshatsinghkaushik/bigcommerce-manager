# 0001. The default local model is Qwen2.5 7B Q4_K_M

Date: 2026-12-17. Status: accepted.

| | |
| --- | --- |
| Problem | the app needs a model that works without a cloud account |
| Tried | a 3B model. It repeated failing calls, typed into buttons and reported counts it never read |
| Decision | Qwen2.5 7B Instruct Q4_K_M, served with `--jinja` and a 16k context |
| Cost | a 4.7 GB download and slower turns than a smaller model |
| Change it only | with repeated test runs that show why |

16k is needed because a page read plus the tool schemas does not fit in 8k.
