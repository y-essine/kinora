# Kinora auto-DJ analysis census

Rows are songs. "steady" share = steady >= 0.15; exit>=70% share is of all songs (an absent exit counts as no). Median exit pos and outro length are over songs that have an exit. Analysis time is the spike's `analysis ... in all` (on the VPS, 4 CPUs, other builds may run at the same time).

| set | songs | drop | exit | exit>=70% | median exit pos | median outro len (s) | steady>=0.15 | bars_sure | median steady | median analysis (s) | median length (s) |
|---|---|---|---|---|---|---|---|---|---|---|---|
| cache | 260 | 67% | 48% | 48% | 92% | 16.8 | 92% | 91% | 0.3 | 5.4 | 210.5 |
| ALL | 260 | 67% | 48% | 48% | 92% | 16.8 | 92% | 91% | 0.3 | 5.4 | 210.5 |

## 10 most suspicious songs (most flags first)

| id | genre | len s | bpm | steady | entry | drop | exit | flags |
|---|---|---|---|---|---|---|---|---|
| 2srAtnxPfJ0 | cache | 1760 | 130 | 0.12 | 13.0 | 92.9 | 1739.9 | exit at 99%; steady 0.12; 1760s long |
| 8Pu6I_7lrk8 | cache | 3127 | 131 | 0.09 | 6.5 | - | - | steady 0.09; 3127s long |
| Ob_EDY9Eiis | cache | 219 | 136 | 0.42 | 7.1 | 7.1 | 212.0 | drop 0.0s after entry; exit at 97% |
| T_WOt6sKmCE | cache | 3608 | 82 | 0.10 | 0.0 | 216.7 | 3189.3 | steady 0.10; 3608s long |
| hm8hzN3qHaQ | cache | 3605 | 139 | 0.09 | 0.0 | 173.3 | - | steady 0.09; 3605s long |
| oUZsVpW2mp0 | cache | 255 | 125 | 0.26 | 32.2 | 32.0 | 247.0 | drop -0.2s after entry; exit at 97% |
| sECXNCEJt04 | cache | 112 | 126 | 0.12 | 12.4 | 12.1 | 103.6 | drop -0.3s after entry; steady 0.12 |
| ss_LXmnp3sE | cache | 218 | 129 | 0.10 | 7.3 | 53.3 | 209.4 | exit at 96%; steady 0.10 |
| ui_4GC4ezCA | cache | 2825 | 101 | 0.09 | 0.0 | 177.6 | - | steady 0.09; 2825s long |
| vtEw0_l_Shc | cache | 3508 | 105 | 0.09 | 49.2 | 253.9 | - | steady 0.09; 3508s long |

Flag counts over all songs: drop Ns after entry: 28, drop -Ns after entry: 25, exit at N%: 20, steady N: 17, Ns long: 6
