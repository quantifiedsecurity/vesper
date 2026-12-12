"""Host-local Anvil test targets used by the Aspect integration task."""

def _anvil_local_test_impl(ctx):
    runner = ctx.file.runner
    executable = ctx.actions.declare_file(ctx.label.name)
    ctx.actions.symlink(output = executable, target_file = runner, is_executable = True)
    return [
        DefaultInfo(executable = executable, runfiles = ctx.runfiles(files = [runner])),
        RunEnvironmentInfo(
            environment = ctx.attr.test_env,
            inherited_environment = [
                "HOME",
                "XDG_RUNTIME_DIR",
                "ANVIL_PODMAN",
                "ANVIL_OCI_LAYOUT",
                "ANVIL_AETHER_VMM",
                "ANVIL_AETHER_KERNEL",
                "ANVIL_AETHER_INITRD",
                "ANVIL_BWRAP",
                "ANVIL_UMOCI",
                "ANVIL_CGROUP_ROOT",
                "ANVIL_VERDICT_CACHE",
            ],
        ),
    ]

anvil_local_test = rule(
    implementation = _anvil_local_test_impl,
    test = True,
    attrs = {
        "runner": attr.label(allow_single_file = True, mandatory = True),
        "test_env": attr.string_dict(),
    },
)
