#ifndef RUNNER_START_ENTRY_H_
#define RUNNER_START_ENTRY_H_

// The entry that makes Windows start this program when the user signs in. It
// belongs to the user, so no administrator is needed. The uninstaller removes
// it, see installer/music.iss.

// Starts the program without a window, in the tray.
constexpr const wchar_t kTrayArgument[] = L"--tray";

// Whether the entry is there, starts this copy of the program, and was not
// turned off in the Task Manager.
bool StartsWithWindows();

// Returns false if Windows refuses.
bool SetStartWithWindows(bool start, bool in_tray);

#endif  // RUNNER_START_ENTRY_H_
