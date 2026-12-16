# Internet Aura Manager speed test

On 16 December 2026, the packaged Windows x64 version 0.4.0 downloaded the same 16 MiB file 19 times. Every saved file matched the original SHA-256. The test used a local HTTP server to isolate the effect of the connection setting.

| Server behavior | 1 connection | 8 connections | 16 connections |
| --- | ---: | ---: | ---: |
| 4 MiB/s per connection | 4.050 s | 0.552 s | 0.327 s |
| 8 MiB/s shared by the whole file | 2.056 s | 2.060 s | 2.052 s |

This 16 MiB workload starts at the configured maximum. The separate [Windows integration test](../tests/windows.cjs) exercises adaptive acceleration on a file just over 36 MiB. It starts with up to four streams, reaches eight on the local range server and compares every saved byte. The feedback loop can reduce concurrency again when throughput stops improving.

Each cell is the median of three transfers. The order of the settings rotated on each pass. The timer ran from the server receiving the first request to the final file appearing on disk. The independent hash check ran after timing. The test used one active file and no application bandwidth cap.

With independent limits, eight connections finished 7.34 times as fast as one and sixteen finished 12.38 times as fast. A shared limit eliminated the benefit. These measurements compare the app against itself under controlled conditions. Actual internet speeds depend on the site, the network and local disk performance.

In a separate trial the server ignored range requests. With eight connections selected, the app used one stream and saved the correct file in 4.036 seconds.

The desktop integration test also simulated a server accepting only two simultaneous ranges. Starting with eight connections, the app received HTTP 429, waited 2.004 seconds for a two-second Retry-After instruction and eventually completed with two connections. The output matched the original bytes.

The [raw results](speed-results.json) include executable and file hashes, observed peak concurrency and all timings. To repeat the [benchmark](../tests/speed.cjs), use the Node and PowerShell test setup in the [README](../README.md) and run `node tests/speed.cjs`. The test uses an isolated app profile under `.lab`.
