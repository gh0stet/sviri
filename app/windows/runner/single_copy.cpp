#include "single_copy.h"

#include "bridge.h"

namespace {
// Marks our WM_COPYDATA. Any other number would do.
constexpr ULONG_PTR kOpenFile = 0x4D555349;

// The first copy may have started a moment ago and not have its window yet.
HWND WaitForWindow(const wchar_t *title) {
  for (int i = 0; i < 200; i++) {
    if (HWND window = ::FindWindow(L"FLUTTER_RUNNER_WIN32_WINDOW", title)) {
      return window;
    }
    ::Sleep(50);
  }
  return nullptr;
}
}  // namespace

bool ClaimSingleCopy(const wchar_t *title, const std::wstring &file,
                     bool show) {
  // The handle stays open until the program ends.
  ::CreateMutex(nullptr, FALSE, L"Local\\io.github.gh0stet.music_app");
  if (::GetLastError() != ERROR_ALREADY_EXISTS) {
    return true;
  }
  HWND window = WaitForWindow(title);
  if (!window) {
    return false;
  }
  if (!file.empty()) {
    COPYDATASTRUCT data{};
    data.dwData = kOpenFile;
    data.cbData = static_cast<DWORD>((file.size() + 1) * sizeof(wchar_t));
    data.lpData = const_cast<wchar_t *>(file.c_str());
    // Waits while the first copy is still starting, which takes a while on a slow
    // computer.
    ::SendMessageTimeout(window, WM_COPYDATA, 0,
                         reinterpret_cast<LPARAM>(&data), SMTO_NORMAL, 30000,
                         nullptr);
  }
  if (!show) {
    return false;
  }
  // It is hidden while only the icon in the tray shows.
  if (::IsIconic(window)) {
    ::ShowWindow(window, SW_RESTORE);
  } else if (!::IsWindowVisible(window)) {
    ::ShowWindow(window, SW_SHOW);
  }
  ::SetForegroundWindow(window);
  return false;
}

bool HandleOpenFile(LPARAM lparam) {
  auto data = reinterpret_cast<const COPYDATASTRUCT *>(lparam);
  if (!data || data->dwData != kOpenFile) {
    return false;
  }
  // Any program can send this, so do not count on the 0 at the end.
  std::wstring file(static_cast<const wchar_t *>(data->lpData),
                    data->cbData / sizeof(wchar_t));
  OpenFile(file.c_str());
  return true;
}
