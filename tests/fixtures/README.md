# Offline media fixtures

The six small binary files here are synthetic ISO BMFF files. They contain a single solid color. The AAC track contains digital silence. No social media content or account data is used. Rust tests read them with `include_bytes!`. The optional `ui-fixtures` build also serves `av.bin` and `recommend.bin` in memory. The normal application does not embed these samples.

`recommend.html` plays the local 303-second sample through a blob URL, pauses at 9 seconds and updates the active card after a delay. All responses, including those for the work detail, are local. In a disposable profile, `web-recommend` tests the feed, `web-recommend-props` supplies the same work through card data, and `web-recommend-detail` supplies the address only on the corresponding detail page. All three must select work 900004 and save a byte-for-byte copy of `recommend.bin`. In `web-recommend-conflict`, the detail player identifies a different work and the download must stop.

The commands below document how these samples were generated with a local FFmpeg 7.1 installation. Neither running the application nor running the tests requires FFmpeg. Encoder builds can produce different bytes.

```powershell
ffmpeg -f lavfi -i "color=c=0x12514b:size=96x160:rate=25:duration=1" -f lavfi -i "anullsrc=r=44100:cl=stereo:d=1" -map_metadata -1 -c:v libx264 -pix_fmt yuv420p -threads 1 -c:a aac -b:a 48k -movflags +faststart -f mp4 av.bin
ffmpeg -f lavfi -i "color=c=0x601543:size=160x96:rate=30:duration=1" -map_metadata -1 -c:v libx264 -pix_fmt yuv420p -threads 1 -an -f mp4 silent.bin
ffmpeg -f lavfi -i "color=c=0x334466:size=128x72:rate=60000/1001:duration=1" -map_metadata -1 -threads 1 -c:v libx265 -x265-params "pools=none:frame-threads=1:log-level=error" -tag:v hvc1 -an -f mp4 hevc.bin
ffmpeg -f lavfi -i "color=c=0x223746:size=128x72:rate=24:duration=1" -map_metadata -1 -threads 1 -c:v libaom-av1 -cpu-used 8 -an -f mp4 av1.bin
ffmpeg -display_rotation:v:0 90 -i av.bin -c copy -map_metadata -1 -f mp4 rotated.bin
ffmpeg -f lavfi -i "color=c=0x165350:size=320x180:rate=1:duration=303" -map_metadata -1 -c:v libx264 -pix_fmt yuv420p -threads 1 -an -movflags +faststart -f mp4 recommend.bin
```
