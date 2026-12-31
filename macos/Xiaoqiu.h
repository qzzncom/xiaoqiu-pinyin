#pragma once
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif
// UTF-8. Results belong to Rust and must be copied before the next call.
void xq_init(const char *resources, const char *user_dir);
void *xq_session(void);
void xq_destroy(void *session);
// Bits 0...7: z/zh, c/ch, s/sh, an/ang, en/eng, in/ing, ian/iang, uan/uang.
void xq_set_fuzzy(void *session, uint32_t mask);
void xq_set_learning(void *session, int32_t enabled);
void xq_finish_learning(void *session, uint64_t token);
int32_t xq_learn_retained(void *session, uint64_t token, uint32_t start, uint32_t length);
const char *xq_key(void *session, int32_t key_code, const char *text, uint32_t flags);
const char *xq_poll(void *session);
const char *xq_select(void *session, int32_t slot);
const char *xq_reset(void *session, int32_t commit);
const char *xq_status(void);
const char *xq_review(void *session, int32_t op);
#ifdef __cplusplus
}
#endif
