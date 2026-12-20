/* Forward the original invocation to the AXL fixture in the source tree. */
#define _POSIX_C_SOURCE 200809L
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static char *required(const char *name) {
    char *value = getenv(name);
    if (!value) {
        fprintf(stderr, "Aspect fixture launcher: missing %s\n", name);
        exit(EXIT_FAILURE);
    }
    return value;
}

int main(int argc, char **argv) {
    if (!argc || !argv[0][0])
        return EXIT_FAILURE;

    char *cwd = getcwd(NULL, 0);
    if (!cwd || chdir(required("VESPER_FIXTURE_SOURCE")) ||
        setenv("PATH", required("VESPER_FIXTURE_PATH"), 1)) {
        perror("Aspect fixture launcher");
        return EXIT_FAILURE;
    }

    char *slash = strrchr(argv[0], '/');
    char *prefix[] = {
        required("VESPER_FIXTURE_ASPECT"), "ci", "tests", "internal",
        "tool-fixture", "--", required("VESPER_FIXTURE_CASE"),
        slash ? slash + 1 : argv[0], cwd,
    };
    const size_t count = sizeof(prefix) / sizeof(prefix[0]);
    /* Include argv[0] (the invoked symlink) and the terminating NULL. */
    char **args = calloc(count + argc + 1, sizeof(*args));
    if (!args) {
        perror("Aspect fixture launcher");
        return EXIT_FAILURE;
    }
    memcpy(args, prefix, sizeof(prefix));
    memcpy(args + count, argv, (argc + 1) * sizeof(*args));
    execv(args[0], args);
    perror("Aspect fixture launcher");
    return EXIT_FAILURE;
}
