"""Package input conventions shared by the Bazel and Buck2 rules."""

LOOM_SOURCE_DIRS = ["src", "src-linux", "src-macos", "src-windows", "src-wasip2"]
LOOM_SOURCE_GLOBS = [directory + "/**/*.ves" for directory in LOOM_SOURCE_DIRS]

# Package-relative include_str inputs and Stage 2 override manifests.
LOOM_ASSET_GLOBS = ["**/*.ves", "**/*.vasm", "data/**", "roots/*.pem", "stage2-override/**/Loom.toml"]
