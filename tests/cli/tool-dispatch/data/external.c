/* External tool fixture for argv, standard streams and signal status. */
#include <signal.h>
#include <stdio.h>

#ifdef SIGNAL_MODE
int main(void) {
    raise(SIGTERM);
    return 1;
}
#else
enum { tool_exit = 7 };

int main(int argc, char **argv) {
    for (int i = 1; i < argc; i++)
        printf("args:%s|", argv[i]);
    putchar('\n');
    for (int c; (c = getchar()) != EOF;)
        putchar(c);
    fputs("err\n", stderr);
    return tool_exit;
}
#endif
