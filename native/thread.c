#include <pthread.h>

// Give this thread the cores that save power, unless nothing else needs the fast ones.
void work_quietly(void) { pthread_set_qos_class_self_np(QOS_CLASS_UTILITY, 0); }
