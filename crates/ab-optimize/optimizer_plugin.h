#ifndef AMIRUST_OPTIMIZER_PLUGIN_H
#define AMIRUST_OPTIMIZER_PLUGIN_H
#ifdef __cplusplus
extern "C" {
#endif

typedef struct {
    int n_params;
    const double* min;
    const double* max;
    const double* step;
    int runs;
    int max_eval;
    unsigned long long seed;
    double (*eval)(void* ctx, const double* params, int n);
    void* ctx;
    double* best_out;
} AmirustOptimizerRequest;

int OptimizerInit(void);
int OptimizerSetOption(const char* name, double value);
int OptimizerRun(const AmirustOptimizerRequest* req);
int OptimizerFinalize(void);

#ifdef __cplusplus
}
#endif
#endif
