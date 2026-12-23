/* Linux terminal fixture. The Vesper driver supplies the compiler command,
 * owns the deadline and checks both halves of the terminal transcript. */
#define _POSIX_C_SOURCE 200809L
#include <errno.h>
#include <pty.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/wait.h>
#include <unistd.h>

enum { terminal_rows = 24, wide_columns = 121, narrow_columns = 40 };
static const char ready[] = "build-viz linker waiting";

static int terminal(char **command) {
    int master, slave, input[2];
    struct winsize size = { .ws_row = terminal_rows, .ws_col = wide_columns };
    if (openpty(&master, &slave, NULL, NULL, &size) != 0 || pipe(input) != 0)
        return 2;
    pid_t child = fork();
    if (child < 0)
        return 2;
    if (child == 0) {
        close(master);
        close(input[1]);
        if (dup2(input[0], STDIN_FILENO) < 0 || dup2(slave, STDERR_FILENO) < 0)
            _exit(2);
        close(input[0]);
        close(slave);
        execv(command[0], command);
        _exit(3);
    }
    close(input[0]);
    close(slave);
    FILE *transcript = fdopen(master, "r");
    if (!transcript)
        return 2;
    char *line = NULL;
    size_t capacity = 0;
    for (;;) {
        ssize_t bytes = getline(&line, &capacity, transcript);
        if (bytes < 0) {
            if (feof(transcript) || errno == EIO)
                break;
            if (errno == EINTR) {
                clearerr(transcript);
                continue;
            }
            return 2;
        }
        if (fwrite(line, 1, bytes, stderr) != (size_t)bytes)
            return 2;
        if (size.ws_col == wide_columns && strstr(line, ready)) {
            size.ws_col = narrow_columns;
            if (ioctl(master, TIOCSWINSZ, &size) < 0 || write(input[1], "\n", 1) != 1)
                return 2;
            close(input[1]);
        }
    }
    free(line);
    fclose(transcript);
    int status;
    if (waitpid(child, &status, 0) != child || !WIFEXITED(status))
        return 2;
    return WEXITSTATUS(status);
}

int main(int argc, char **argv) {
    if (argc >= 3 && strcmp(argv[1], "--terminal") == 0)
        return terminal(argv + 2);
    fprintf(stderr, "%s\n", ready);
    fflush(stderr);
    if (getchar() == EOF)
        return 2;
    argv[0] = "cc";
    execvp(argv[0], argv);
    return 3;
}
