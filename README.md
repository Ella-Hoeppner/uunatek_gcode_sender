personal tooling for sending gcode files to the Uunatek 3.0 plotter

# Useful commands:

For Auto-syncing this directory to the raspberry pi:

```
rsync -av --exclude target/ --exclude .git/ /Users/ella/repos/rs/uunatek_gcode_sender/ user@raspberrypi.local:/home/user/repos/uunatek_gcode_sender/ && \
fswatch -o /Users/ella/repos/rs/uunatek_gcode_sender | xargs -n1 -I{} rsync -av --exclude target/ --exclude .git/ /Users/ella/repos/rs/uunatek_gcode_sender/ user@raspberrypi.local:/home/user/repos/uunatek_gcode_sender/
```

For running cargo as a background process on the pi and logging to a file, so it won't get disrupted if the ssh window closes (run from the pi itself):

```
nohup cargo run > plotter.log 2>&1 &
```