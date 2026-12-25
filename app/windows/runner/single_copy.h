#ifndef RUNNER_SINGLE_COPY_H_
#define RUNNER_SINGLE_COPY_H_

#include <windows.h>

#include <string>

// Two copies would play over each other and scan the same library twice, so only
// one runs at a time. Returns false if there is one already. Then that copy has
// been brought to the front, if |show| says so, and plays |file|, unless it is
// empty.
bool ClaimSingleCopy(const wchar_t *title, const std::wstring &file, bool show);

// Handles WM_COPYDATA from a second start. Returns false if it is not from one.
bool HandleOpenFile(LPARAM lparam);

#endif  // RUNNER_SINGLE_COPY_H_
