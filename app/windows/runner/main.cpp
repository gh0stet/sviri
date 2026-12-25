#include <flutter/dart_project.h>
#include <flutter/flutter_view_controller.h>
#include <windows.h>

#include "flutter_window.h"
#include "utils.h"

namespace {
constexpr const wchar_t kTitle[] = L"Music";

// The app starts itself with administrator rights to change its firewall rules,
// see the firewall folder. Returns false if the command line is not about that.
bool RunFirewallCommand(const wchar_t *command_line, int *exit_code) {
  if (::wcsncmp(command_line, L"--", 2) != 0) {
    return false;
  }
  HMODULE library = ::LoadLibraryEx(L"music_bridge.dll", nullptr,
                                    LOAD_LIBRARY_SEARCH_APPLICATION_DIR |
                                        LOAD_LIBRARY_SEARCH_SYSTEM32);
  if (!library) {
    return false;
  }
  using Command = bool (*)(const wchar_t *, int *);
  auto run = reinterpret_cast<Command>(
      ::GetProcAddress(library, "music_firewall_command"));
  return run && run(command_line, exit_code);
}
}  // namespace

int APIENTRY wWinMain(_In_ HINSTANCE instance, _In_opt_ HINSTANCE prev,
                      _In_ wchar_t *command_line, _In_ int show_command) {
  int exit_code = EXIT_SUCCESS;
  if (RunFirewallCommand(command_line, &exit_code)) {
    return exit_code;
  }

  // Two copies would play over each other and scan the same library twice, so a
  // second start only brings the first window to the front. The handle stays
  // open until the program ends.
  ::CreateMutex(nullptr, FALSE, L"Local\\io.github.gh0stet.music_app");
  if (::GetLastError() == ERROR_ALREADY_EXISTS) {
    if (HWND window = ::FindWindow(L"FLUTTER_RUNNER_WIN32_WINDOW", kTitle)) {
      if (::IsIconic(window)) {
        ::ShowWindow(window, SW_RESTORE);
      }
      ::SetForegroundWindow(window);
    }
    return EXIT_SUCCESS;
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

  std::vector<std::string> command_line_arguments =
      GetCommandLineArguments();

  project.set_dart_entrypoint_arguments(std::move(command_line_arguments));

  FlutterWindow window(project);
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
