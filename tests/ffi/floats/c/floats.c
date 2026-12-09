#include <stdint.h>

/* a * n + b: a double, an int and a float, so the integer and float
   argument registers are both in use. */
double mix(double a, int32_t n, float b) { return a * (double)n + (double)b; }

static float half(float x) { return x / 2.0f; }

/* Eight doubles and two more: the last two go on the stack (SysV and
   AAPCS64 have eight float argument registers). */
double sum10(double a, double b, double c, double d, double e, double f,
             double g, double h, double i, double j) {
    return a + 2.0 * b + 3.0 * c + 4.0 * d + 5.0 * e + 6.0 * f + 7.0 * g +
           8.0 * h + 9.0 * i + 10.0 * j;
}

/* The address of `half`. */
float (*halver(void))(float) { return half; }

/* A midpoint-rule integral of `f` over [a, b]. */
double integrate(double (*f)(double), double a, double b, uint32_t steps) {
    double width = (b - a) / (double)steps;
    double sum = 0.0;
    for (uint32_t i = 0; i < steps; i++)
        sum += f(a + ((double)i + 0.5) * width) * width;
    return sum;
}
