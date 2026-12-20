# microsandbox, with memory given back to the Mac

Bosun's Isolated VM level runs on [microsandbox](https://github.com/superradcompany/microsandbox)
(Apache-2.0, see `LICENSE`). On macOS the stock runtime never gives a VM's freed memory back to
the machine ([issue #1938](https://github.com/superradcompany/microsandbox/issues/1938)): a VM that
once used 2 GB keeps 2 GB. With one VM per agent that adds up, so on Apple silicon Bosun installs
its own build of `msb` with one patch.

- **The patch**: `libkrun-balloon-free-pages.patch`, against microsandbox's libkrun
  (`superradcompany/libkrun` at `77cad8a1`). It is a port of
  [libkrun PR #931](https://github.com/containers/libkrun/pull/931): when the guest reports free
  2 MiB blocks through the balloon, the host replaces those pages, so macOS takes them back.
  Measured: 1.5 GB used then freed, stock stays at 2.3 GB, patched drops to 261 MB in 40 s.
- **Known gap**: `msb snapshot` dirty-page tracking is not handled. Bosun does not use snapshots.
- **Linux** is not affected and gets the stock runtime.
- **When this goes away**: once microsandbox ships memory return, Bosun pins that release and
  this folder is removed.

## What "Set up" installs

`host.vm_setup` (the "Set up" button under "Where it runs") downloads, with checksums pinned in
`crates/bosund/src/vm.rs`:

1. microsandbox's own release bundle for this machine (`msb` and `libkrunfw`), from
   microsandbox's GitHub release, into `~/.microsandbox`;
2. on Apple silicon, Bosun's patched `msb` from Bosun's GitHub release
   `microsandbox-<version>-bosun.<n>`, put in place of the stock one (kept as `msb.stock`).
   If that download fails, the stock runtime stays and VMs still work.

## Building and publishing the patched `msb`

```sh
sh third_party/microsandbox/build.sh          # builds into third_party/microsandbox/dist/
sh third_party/microsandbox/build.sh publish  # also makes the GitHub release (needs gh)
```

The script prints the file's SHA-256. A new build has a new checksum: put it in `MSB_PATCHED` in
`crates/bosund/src/vm.rs` before publishing.
