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

## Official times

After a race the organisers publish a results list. The app can read it and put the official time of each of your runs beside the one you measured. Cut your runs into clips and fill in the paddler and boat class first: that is how the app finds them in the list.

![Official times: your runs on the left, the results list on the right](../images/official-times.png)

1. Choose **File ▾ → Official times…** and click **Choose a results list…**, or drop the list on the window. It can be a PDF or a CSV file.
2. On the right is everything the app read. Check a few lines against the list itself.
3. On the left are your runs. The app has already chosen a time for the runs whose paddler it found in a class that fits the boat class (*MK1*, *K1 MEN DIV 2* and *Women's Kayak* fit K1). It tells runs apart by the time you measured. If that doesn't help, it takes your clips in their order, but only if you have as many clips of this paddler as the list has runs. Where it isn't sure it chooses nothing, or it says in yellow what to check: the name, the class, which run it is, or that the list has no penalties for a slalom run.
4. To change a choice, click a run on the left and then a time in the list, which you can search by name or club and narrow down to one class. **✕** takes the time away.
5. Click **Use these times**. Nothing is changed before that, and `Ctrl+Z` takes it back.

A run that has an official time keeps it when you open another list, so a second race doesn't change the first. To replace it, click the run and choose another time. To take it away for good, open **Official times…** again, click **✕** beside the run and then **Use these times**. No list is needed for that. If you changed the paddler of a run since, the window tells you that the list has no such time for the new one.

The official time is the time from start to finish without penalties, because that is what you measure in the video. Penalties stand behind it: *98.45 +4 s (+0.12)* is a run of 98.45 seconds with 4 penalty seconds, and the race's time is 0.12 seconds longer than yours. It is shown in the leaderboard, its CSV export and the PDF report. The CSV file has the difference in a column of its own. The place is only kept if it is the place in the class, not one in a list of all classes together. The app shows what the list says, even where that is plainly wrong, and never changes the times or penalties you marked yourself.

**Other people in the list.** Only the times of your own runs are kept: the race, class, run, time, penalty, place and the gap to the winner. The names and times of everyone else are gone when the window closes.

### Which lists work

- **PDF:** a list with text that you can select and a row of headings such as *Pos, Name, Club, Time*. A scanned or photographed list can't be read. A PDF that LibreOffice or a similar program made from a table works too.
- **CSV:** a table with a row of headings, separated by commas, semicolons or tabs. It needs a column for the name (*Name*, or *First name* and *Last name*) and one for the time (*Time*, *Run 1*, *Run 2*, *Elapsed 1* or *Total*). It can also have *Class*, *Club*, *Position*, *Penalty* (or *Pen 1*, *Pen 2*) and *Behind*. An Excel or LibreOffice file has to be saved as CSV first. Excel's *Unicode text* works as well.

The class can stand in a column or in a line above each table.

| Kind of list | How it was tried |
|---|---|
| Wildwater sprint with two runs, PDF (*Start 1, Finish 1, Elapsed 1*) | With a real list |
| British slalom, PDF and CSV (*Run1 Time, Pen, Total, Run2 …, Best*) | With made-up lists of the same shape as published ones |
| Slalom or wildwater with one run in each list, PDF (*Rank, Name, Time, Penalty Seconds, Total Time, Behind*) | The same |
| Slalom with both runs in one table, PDF (*1st Run, 2nd Run, Best* over the columns) | The same |
| Club tables with numbers in the headings (*Time 1, Pen 1, Total 1*) | The same |

So look closely at the first slalom list you open. The app checks that time and penalties add up to the total. If they don't in most rows, it doesn't read the list; if they don't in a single row, it doesn't choose that run by itself. If a list is not read properly, save it as CSV with the headings above.

## Columns

| Column | Meaning |
|---|---|
| **Paddler**, **Clip**, **Discipline**, **Class** | From the clip's run metadata. |
| **Penalty** | *Clean*, or the per-gate penalties and their total (for example *G2 +2 = 2 s*). |
| **Splits (s)** | Time from the start gate to each split gate. |
| **Run (s)** | Start to finish, without penalties. |
| **Official (s)** | The time from the race's results list, and in brackets how much longer (+) or shorter (-) it is than the run time you measured. *DNF*, *DNS* and *DSQ* stand for a run that was not finished, not started or disqualified. Only there once a run has an [official time](#official-times). |
| **Total (s)** | Run time plus penalties. The table starts sorted on this column, fastest first. |
| **Δ fastest** | Seconds behind the fastest total among the runs shown of the same discipline and class (*fastest* for the leader of each). |
| **Peak km/h**, **Avg km/h** | Top and average boat speed between start and finish. |
| **Strokes/min** | Average stroke rate from the strokes marked in the Clip Editor. |

To make room for the official times, three headings are shorter beside them: **Splits**, **Peak** and **Avg**.

A dash (—) means the value can't be worked out yet, for example a run with no gate crossings.
