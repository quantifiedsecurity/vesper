# Recorded scene frames

`aspect ci test-vulkan-anvil` runs the scene executable in [`../../vesper/present`](../../vesper/present) over these inputs on lavapipe. Each `.out` file is the exact output for the `.in` file of the same name; a `refused-` input is one the executable rejects without writing output.

## Formats

All words are little-endian. A scene record is `width`, `height`, `instance count`, `time` (`f32`) and `triangle count`, then each instance (position and velocity as six `f32` values, then `first`, `count` and `occluder` as `u32`), then each triangle (three vertices and an albedo as twelve `f32` values). A single-scene input is one record. A framed input prefixes each record with its size as a `u32`. A stream manifest replaces each record's triangles with a leading `u64` offset into `stream.assets`.

A frame is the RGBA8 image, one visibility byte per instance and the farthest depth as an `f32`. A framed output is the frames in input order.

## Cases

| Name | Scene |
|---|---|
| `tail-t0`, `tail-t1`, `tail-t2`, `tail-t4` | 33 by 17, a wall and an approaching object as the first and last of 17 instances, at times 0, 1, 2 and 4 |
| `empty` | 33 by 17 with no instances |
| `shadow` | A wall with an object in front of it casting a shadow, with a green back triangle |
| `sequence` | The six scenes above in that order, then `tail-t0` again |
| `ring` | `sequence` three times, so that every ring size reuses its slots |
| `stream` | The six scenes, with their triangles in `stream.assets` |
| `viewport` | An empty 64 by 48 scene, which the Wayland mode shows |
| `plane-extent.out` | The width and height that start an exported frame |

## Re-recording

Run the executable with the same arguments as the check in `.aspect/lib/ignis-scene.axl` and copy its output over the `.out` file. Review the change in pixels before committing it: these frames are the only reference for the executable's output.
