# Leaderboard / Summary

[← Back to the guide](../README.md)

Every clip in the project as one row, with its run details, split times, penalties, speeds and stroke rate. It updates as you edit clips.

![Leaderboard with numbered controls](../images/leaderboard.png)

| # | Control | What it does |
|---|---|---|
| 1 | Summary line | How many runs there are, how many are timed, and what is missing for the rest. A run is **timed** once it has Start and Finish gate crossings. Speeds need a bow & stern track and a calibration, or distances between split gates. |
| 2 | **Export CSV…** | Saves the table as a CSV file, with one column per split gate, that Excel, LibreOffice Calc and Google Sheets open. Only the rows shown by the filters are exported. A name that starts with `=`, `+`, `-` or `@` gets an apostrophe in front, so the spreadsheet does not take it for a formula. |
| 3 | Group filter | Only runs in one clip group (groups are made in Overlay & Compare). |
| 4 | Discipline filter | Only Slalom, Wildwater Sprint or Wildwater Classic runs. |
| 5 | Class filter | Only K1, C1, Kayak Cross or Other. |
| 6 | Search | Only runs whose paddler or clip name contains the text. A **Show all** button appears while any filter is on. |
| 7 | Column headers | Click a header to sort by it; click again to reverse. |
| 8 | Runs | One row per clip. **Ctrl+click** a row to open that clip in the Clip Editor. |
| 9 | Hint | Reminder of the two mouse actions above. |
| 10 | **Time lost at each gate** · **Perfect run** | Two pages. **Perfect run** is [explained below](#perfect-run). **Time lost at each gate** is a chart with one line per timed run: how many seconds it is behind the best split at each gate (0 = fastest there). It shows where on the course time was won or lost. |

## Perfect run

What a paddler could do by putting the best parts of their runs together: the fastest time from every gate to the next, taken from all of their runs and added up. It needs two or more finished runs of the same paddler in the same discipline and class, with the same gates. Each paddler is one row:

![Perfect run: one row per paddler](../images/perfect-run.png)

| Column | Meaning |
|---|---|
| **Runs** | How many finished runs were looked at. |
| **Best run (s)** | The fastest of them, without penalties. |
| **Perfect run (s)** | The best parts added up. |
| **To gain (s)** | How much faster that is than the best run. |
| **Where** | The parts of the course where another run was faster than the best one, with how much and in which run. |

A gate without a time in one of the runs is passed over, so that all runs are measured on the same parts. The filters above the table count here too.

## Columns

| Column | Meaning |
|---|---|
| **Paddler**, **Clip**, **Discipline**, **Class** | From the clip's run metadata. |
| **Penalty** | *Clean*, or the per-gate penalties and their total (for example *G2 +2 = 2 s*). |
| **Splits (s)** | Time from the start gate to each split gate. |
| **Run (s)** | Start to finish, without penalties. |
| **Total (s)** | Run time plus penalties. The table starts sorted on this column, fastest first. |
| **Δ fastest** | Seconds behind the fastest total among the runs shown of the same discipline and class (*fastest* for the leader of each). |
| **Peak km/h**, **Avg km/h** | Top and average boat speed between start and finish. |
| **Strokes/min** | Average stroke rate from the strokes marked in the Clip Editor. |

A dash (—) means the value can't be worked out yet, for example a run with no gate crossings.
