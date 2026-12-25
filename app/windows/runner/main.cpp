#include <flutter/dart_project.h>
#include <flutter/flutter_view_controller.h>
#include <windows.h>

#include <shellapi.h>

#include <string>

#include "bridge.h"
#include "flutter_window.h"
#include "single_copy.h"
#include "start_entry.h"
#include "utils.h"

namespace {
constexpr const wchar_t kTitle[] = L"Music";

// The file that the app was started to play, as Explorer does it, or nothing.
// Options start with "--", and a full path never does.
std::wstring FileToOpen() {
  int count = 0;
  wchar_t **arguments = ::CommandLineToArgvW(::GetCommandLineW(), &count);
  std::wstring file;
  if (arguments && count > 1 && ::wcsncmp(arguments[1], L"--", 2) != 0) {
    // Relative to the folder that this copy was started in, which the copy that
    // plays the file does not know.
    DWORD size = ::GetFullPathName(arguments[1], 0, nullptr, nullptr);
    file.resize(size);
    file.resize(::GetFullPathName(arguments[1], size, file.data(), nullptr));
  }
  ::LocalFree(arguments);
  return file;
}

// Explorer starts the app in the folder of the song. Staying there would keep
// that folder from being deleted and its USB stick from being ejected.
void LeaveFolder() {
  wchar_t path[MAX_PATH];
  DWORD length = ::GetModuleFileName(nullptr, path, MAX_PATH);
  if (length == 0 || length == MAX_PATH) {
    return;
  }
  *::wcsrchr(path, L'\\') = 0;
  ::SetCurrentDirectory(path);
}
}  // namespace

int APIENTRY wWinMain(_In_ HINSTANCE instance, _In_opt_ HINSTANCE prev,
                      _In_ wchar_t *command_line, _In_ int show_command) {
  int exit_code = EXIT_SUCCESS;
  if (RunFirewallCommand(command_line, &exit_code)) {
    return exit_code;
  }

  const bool start_in_tray = ::wcscmp(command_line, kTrayArgument) == 0;
  std::wstring file = FileToOpen();
  LeaveFolder();
  if (!ClaimSingleCopy(kTitle, file, !start_in_tray)) {
    return EXIT_SUCCESS;
  }
  // Before Flutter, which takes longer to start than the music.
  if (!file.empty()) {
    OpenFile(file.c_str());
  }

  // Attach to console when present (e.g., 'flutter run') or create a
  // new console when running with a debugger.
  if (!::AttachConsole(ATTACH_PARENT_PROCESS) && ::IsDebuggerPresent()) {
    CreateAndAttachConsole();
  }

  // Initialize COM, so that it is available for use in the library and/or
  // plugins.
  ::CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);

  flutter::DartProject project(L"data");

  FlutterWindow window(project, start_in_tray);
  Win32Window::Point origin(10, 10);
  Win32Window::Size size(1280, 720);
  if (!window.Create(kTitle, origin, size)) {
    return EXIT_FAILURE;
  }
  window.SetQuitOnClose(true);

  ::MSG msg;
  while (::GetMessage(&msg, nullptr, 0, 0)) {
    ::TranslateMessage(&msg);
    ::DispatchMessage(&msg);
  }

  ::CoUninitialize();
  return EXIT_SUCCESS;
}
