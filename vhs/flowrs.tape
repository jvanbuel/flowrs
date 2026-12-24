# Records vhs/flowrs.gif. Run from the repository root: vhs vhs/flowrs.tape
#
# Needs a local Airflow with the example DAGs, example_bash_operator unpaused
# with a few finished runs, and a flowrs config holding only that server:
# - point XDG_CONFIG_HOME at a separate directory, so no real environments show
# - set active_server, so flowrs opens on the DAG list
# - move ~/.flowrs away if it exists: with two config files flowrs opens on a
#   warning, which swallows the keys below
#
# Git LFS stores the GIF. jj does not run LFS filters, so commit the pointer
# that `git lfs clean` prints, and upload the file with `git lfs push`.

Output vhs/flowrs.gif
Require flowrs

Set Shell zsh
Set Framerate 24
Set FontSize 20
Set Width 1600
Set Height 900
Set Padding 20

Sleep 0.5s
Type "flowrs"
Enter
Sleep 4s

# Find a DAG and open its runs
Type "/bash_op"
Sleep 0.7s
Enter
Sleep 1.2s
Enter
Sleep 1.5s

# Trigger a run
Type "t"
Sleep 1.2s
Tab
Sleep 0.4s
Type "h"
Sleep 0.4s
Enter
Sleep 2.5s

# Open it, and watch the Gantt chart fill in
Type "k"
Sleep 0.3s
Enter
Sleep 7s

# DAG graph
Type "d"
Sleep 2.5s
Escape
Sleep 0.7s

# Logs, with a search
Type "jj"
Sleep 0.5s
Enter
Sleep 2s
Type "/echo"
Sleep 0.5s
Enter
Sleep 2s
Escape
Sleep 0.5s
Type "q"
Sleep 0.5s