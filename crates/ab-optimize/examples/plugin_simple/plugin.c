#include "../../optimizer_plugin.h"
#include <math.h>
#include <string.h>

static int g_max_eval = 200;
static int g_calls = 0;

int OptimizerInit(void) { g_calls = 0; g_max_eval = 200; return 0; }

int OptimizerSetOption(const char* name, double value) {
    if (strcmp(name, "MaxEval") == 0 && value > 0) {
        g_max_eval = (int)value;
    }
    return 0;
}

int OptimizerRun(const AmirustOptimizerRequest* req) {
    int n = req->n_params;
    double best_score = -1e300;
    for (int i = 0; i < n; ++i) req->best_out[i] = req->min[i];
    int budget = g_max_eval;
    if (req->max_eval > 0 && req->max_eval < budget) budget = req->max_eval;
    /* simple deterministic coordinate grid search using callback */
    if (n <= 0) return 1;
    for (int it = 0; it < budget; ++it) {
        double x[32];
        for (int i = 0; i < n; ++i) {
            double step = req->step[i] > 0 ? req->step[i] : (req->max[i] - req->min[i]) / 8.0;
            if (step <= 0) step = 1.0;
            double count = floor((req->max[i] - req->min[i]) / step + 1e-9) + 1.0;
            double idx = fmod((double)it, count);
            x[i] = req->min[i] + idx * step;
            if (x[i] > req->max[i]) x[i] = req->max[i];
        }
        double sc = req->eval(req->ctx, x, n);
        g_calls++;
        if (sc > best_score) {
            best_score = sc;
            for (int i = 0; i < n; ++i) req->best_out[i] = x[i];
        }
    }
    return 0;
}

int OptimizerFinalize(void) { return 0; }
