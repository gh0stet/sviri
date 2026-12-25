#include "bridge.h"

#include <windows.h>

namespace {
FARPROC Find(const char *name) {
  // Only from our own folder. This runs before Dart loads the same library.
  HMODULE library = ::LoadLibraryEx(L"music_bridge.dll", nullptr,
                                    LOAD_LIBRARY_SEARCH_APPLICATION_DIR |
                                        LOAD_LIBRARY_SEARCH_SYSTEM32);
  return library ? ::GetProcAddress(library, name) : nullptr;
}
}  // namespace

bool RunFirewallCommand(const wchar_t *command_line, int *exit_code) {
  if (::wcsncmp(command_line, L"--", 2) != 0) {
    return false;
  }
  using Command = bool (*)(const wchar_t *, int *);
  auto run = reinterpret_cast<Command>(Find("music_firewall_command"));
  return run && run(command_line, exit_code);
}

void OpenFile(const wchar_t *path) {
  using Open = void (*)(const wchar_t *);
  if (auto open = reinterpret_cast<Open>(Find("music_open_file"))) {
    open(path);
  }
}
