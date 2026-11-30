# starcli

A single-binary CLI that draws a live ASCII constellation of servers.

Hosts are scattered arbitrarily across a randomly generated space backdrop.
Every host is a star: reachable servers blaze and twinkle, unreachable ones
stay dim specks, and links run between them. Each launch gets a fresh sky;
`--seed` reproduces a layout. The frame is regenerated continuously, so the
sky is never static.

The sky is deliberately bare by default — just stars, links and backdrop.
Turn on extras as you like: `--info` for the text readout, `--packets` for
moving packets, `--comets` for the occasional comet.

```
                                             .
                                           .            .     ,
           '                                                                  .       .\|/
            -*-                                                                 --+--
       .     |
              \                                      \|/.                     /
              |                 \|/.                --+--                     |
               \               --*--                ./|\                     /
               |               ./|\               /-    \                  /
     .          \             /  |.             /-     .|                /
                '           _/   |            /- . .        \              /
      .          \       . /     |          /-                \            |
          .      |       _/      \         /                    \           |
         '        \    _/    .    -      /-                       \         /
                  |   /           |    /-              '            \      /
    .             \|//            |  /-                               \    /
                 --+--          .\|/-                                 '-\
                  /|\           --+--                                     -----\
                                 /|\.                                          ----\ \|/.
                                                                                     --*--
```

## Build

Requires the Rust toolchain and the MSVC linker (VS Build Tools) on Windows,
or `cc` on Linux/macOS.

```powershell
# Windows, from PowerShell
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
cargo build --release
# -> target\release\starcli.exe  (fully standalone, ~325 KB)
```

```sh
# Linux / macOS (native)
cargo build --release
# -> target/release/starcli
```

### Linux binary, cross-compiled from Windows

No WSL, Docker, MinGW or musl-gcc required: Rust ships the musl target's libc
and startup objects, and its bundled `rust-lld` links them into a fully static
ELF.

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-linux.ps1
# -> target\x86_64-unknown-linux-musl\release\starcli
```

### Prebuilt binaries

`dist/` holds both release builds plus SHA-256 checksums:

| File | Target |
| --- | --- |
| `starcli-v0.3.0-windows-x86_64.exe` | Windows x86-64 |
| `starcli-v0.3.0-linux-x86_64` | Linux x86-64, static (musl, no libc deps) |
| `starcli-v0.3.0-linux-x86_64.tar.gz` | Same binary, tar preserves mode `0755` |

On Linux, either `chmod +x starcli-v0.3.0-linux-x86_64`, or extract the tarball
`tar xzf starcli-v0.3.0-linux-x86_64.tar.gz` — the executable bit is stored in
the archive. It runs on any x86-64 Linux distribution; nothing needs installing.

There are no third-party crates; both binaries are self-contained.

## Usage

```
starcli [OPTIONS] [HOST]...
```

Run it with no arguments for a small demo constellation. Otherwise:

```sh
starcli github.com 1.1.1.1 8.8.8.8
starcli --file hosts.txt --interval 0.5
starcli --tcp 443 github.com:443 cloudflare.com:443
starcli --info --packets github.com 1.1.1.1      # text readout + packets
starcli --comets --seed 42 github.com 1.1.1.1    # repeatable comet sky
starcli --once github.com 192.0.2.1              # one frame, then exit
```

| Option | Meaning |
| --- | --- |
| `-f, --file <PATH>` | Read hosts, one per line, `#` starts a comment |
| `-i, --interval <SEC>` | Redraw / flicker interval (default `0.25`) |
| `--probe-every <SEC>` | Seconds between probes of a host (default `3`) |
| `-t, --timeout <MS>` | Probe timeout in ms (default `1500`) |
| `--tcp [PORT]` | Use a TCP connect instead of ICMP (default port `443`) |
| `--info` | Show the host legend, per-star labels and status footer (off by default) |
| `--packets` | Show moving packets along live links (off by default) |
| `--comets` | Let an occasional comet streak across the sky (off by default) |
| `--seed <N>` | Reproduce a sky (stars + backdrop); default is random per launch |
| `--once` | Probe once, print a single frame, exit |
| `--frames <N>` | Render N frames then exit (for recording/tests) |

The defaults are bare: no text, no packets. `--info`, `--packets` and
`--comets` each turn one on, and the `--no-*` forms turn them back off.

Up to 32 hosts. Press `Ctrl+C` to quit.

## How it works

- **Probing.** By default it runs the OS `ping` (ICMP) and requires a real
  `TTL` in the reply — this avoids raw sockets, which need admin/root. On
  Windows it also rejects the "Destination host unreachable" reply that ping
  reports with exit code 0. `--tcp` switches to a plain TCP connect, which is
  handy when ICMP is firewalled.
- **Scattered layout.** Stars are placed with no fixed shape: the sky is cut
  into a shuffled, jittered grid sized for the terminal's 2:1 cells, then a
  short relaxation pass pushes the 5x3 star boxes apart. A collinearity guard
  re-rolls near-straight skies (common with three hosts) and, as a last resort,
  nudges the most in-line star sideways. Positions are seeded, so they stay
  put between frames and `--seed` reproduces them exactly.
- **Space backdrop.** Each run generates a random starfield (`.` `'` `,` `:`)
  with a few faint dust/nebula blobs; a third of the specks twinkle at their
  own phase. It is static for the run and only ever fills empty cells, so it
  never covers links, labels or stars.
- **Comets.** With `--comets`, roughly every 75 s a comet crosses the sky for
  a few seconds, picking a fresh seeded path each time; its head and `~ - .`
  tail only ever use empty cells.
- **Connections.** A minimum spanning tree over on-screen distance links every
  server without a ring or a hub; networks of ≤10 hosts get their nearest
  neighbour edges too, which adds a few organic loops. Lines are chased with
  Bresenham, picking `/ \ - _ |` from each step and `+` at crossings.
- **Big stars.** A live server is a 5x3 starburst (`\|/` / `--*--` / `/\`)
  with diagonal corner sparkles, alternating sparkle corners and an occasional
  wink; a dead host stays a single `'` or `.`.
- **Animation.** Links with two live ends can carry an `o` packet that moves
  each frame (`--packets`).
- **Repainting.** On a real console the cursor is homed each frame and the art
  is redrawn in place. Piped or redirected output (and `--frames`) gets one
  frame per block so logs stay readable.

## Platform notes

- Windows: uses `GetConsoleScreenBufferInfo` / `SetConsoleCursorPosition`.
- Linux/macOS: one `ioctl(TIOCGWINSZ)` for size, ANSI `ESC[H` to home.
- Linux release builds are static-pie musl ELFs (`e_machine=62`, no `PT_INTERP`,
  no `DT_NEEDED`), so they have no glibc or libgcc dependency.
- Sizing falls back to `$COLUMNS`/`$LINES`, then to a 100×32 default. With
  `--info` on, the legend truncates first; star boxes and labels drop out
  gracefully rather than scribbling over the art.
