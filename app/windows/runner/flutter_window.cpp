#include "flutter_window.h"

#include <flutter/standard_method_codec.h>

#include <optional>

#include "flutter/generated_plugin_registrant.h"
#include "resource.h"
#include "single_copy.h"
#include "start_entry.h"
#include "utils.h"

namespace {

// Flutter wakes up every 14 ms for touchpad gestures, also without a visible
// window. The number and interval are from flutter_window.cc in its engine. If
// they change there, this does nothing.
constexpr UINT_PTR kGestureTimer = 1;
constexpr UINT kGestureTimerMs = 14;

}  // namespace

FlutterWindow::FlutterWindow(const flutter::DartProject& project,
                             bool start_in_tray)
    : project_(project), start_in_tray_(start_in_tray) {}

FlutterWindow::~FlutterWindow() {}

bool FlutterWindow::OnCreate() {
  if (!Win32Window::OnCreate()) {
    return false;
  }

  RECT frame = GetClientArea();

  // The size here must match the window dimensions to avoid unnecessary surface
  // creation / destruction in the startup path.
  flutter_controller_ = std::make_unique<flutter::FlutterViewController>(
      frame.right - frame.left, frame.bottom - frame.top, project_);
  // Ensure that basic setup of the controller was successful.
  if (!flutter_controller_->engine() || !flutter_controller_->view()) {
    return false;
  }
  RegisterPlugins(flutter_controller_->engine());
  SetChildContent(flutter_controller_->view()->GetNativeWindow());

  HICON icon = static_cast<HICON>(::LoadImage(
      ::GetModuleHandle(nullptr), MAKEINTRESOURCE(IDI_APP_ICON), IMAGE_ICON,
      ::GetSystemMetrics(SM_CXSMICON), ::GetSystemMetrics(SM_CYSMICON),
      LR_SHARED));
  tray_ = std::make_unique<Tray>(
      GetHandle(), icon, [this](Tray::Command c) { OnTrayCommand(c); });
  tray_->SetEnabled(start_in_tray_);
  if (start_in_tray_) {
    SetIdle(true);
  }
  channel_ = std::make_unique<flutter::MethodChannel<flutter::EncodableValue>>(
      flutter_controller_->engine()->messenger(), "music_app/tray",
      &flutter::StandardMethodCodec::GetInstance());
  channel_->SetMethodCallHandler(
      [this](const Call& call, std::unique_ptr<Result> result) {
        OnCall(call, std::move(result));
      });

  window_channel_ =
      std::make_unique<flutter::MethodChannel<flutter::EncodableValue>>(
          flutter_controller_->engine()->messenger(), "music_app/window",
          &flutter::StandardMethodCodec::GetInstance());
  window_channel_->SetMethodCallHandler(
      [this](const Call& call, std::unique_ptr<Result> result) {
        const bool* on = std::get_if<bool>(call.arguments());
        if (call.method_name() == "setFullScreen" && on) {
          SetFullScreen(*on);
          result->Success();
        } else {
          result->NotImplemented();
        }
      });

  flutter_controller_->engine()->SetNextFrameCallback([&]() {
    if (!start_in_tray_) {
      this->Show();
    }
  });

  // Flutter can complete the first frame before the "show window" callback is
  // registered. The following call ensures a frame is pending to ensure the
  // window is shown. It is a no-op if the first frame hasn't completed yet.
  flutter_controller_->ForceRedraw();

  return true;
}

void FlutterWindow::OnDestroy() {
  tray_ = nullptr;
  channel_ = nullptr;
  window_channel_ = nullptr;
  if (flutter_controller_) {
    flutter_controller_ = nullptr;
  }

  Win32Window::OnDestroy();
}

void FlutterWindow::OnCall(const Call& call, std::unique_ptr<Result> result) {
  const std::string& method = call.method_name();
  const bool* on = std::get_if<bool>(call.arguments());
  if (method == "setTray" && on) {
    // Keeps the way that Windows starts the app in step.
    if (StartsWithWindows()) {
      SetStartWithWindows(true, *on);
    }
    tray_->SetEnabled(*on);
    if (!*on && start_in_tray_) {
      Open();
    }
    result->Success();
  } else if (method == "setPlaying") {
    const auto& state = std::get<flutter::EncodableList>(*call.arguments());
    tray_->SetState(Utf16FromUtf8(std::get<std::string>(state[0])),
                    std::get<bool>(state[1]));
    result->Success();
  } else if (method == "startsWithWindows") {
    result->Success(flutter::EncodableValue(StartsWithWindows()));
  } else if (method == "setStartWithWindows" && on) {
    if (SetStartWithWindows(*on, tray_->enabled())) {
      result->Success();
    } else {
      result->Error("refused", "Windows did not allow the change");
    }
  } else {
    result->NotImplemented();
  }
}

void FlutterWindow::OnTrayCommand(Tray::Command command) {
  switch (command) {
    case Tray::Command::kOpen:
      Open();
      break;
    case Tray::Command::kToggle:
      channel_->InvokeMethod("toggle", nullptr);
      break;
    case Tray::Command::kNext:
      channel_->InvokeMethod("next", nullptr);
      break;
    case Tray::Command::kPrevious:
      channel_->InvokeMethod("previous", nullptr);
      break;
    case Tray::Command::kQuit:
      quitting_ = true;
      ::PostMessage(GetHandle(), WM_CLOSE, 0, 0);
      break;
  }
}

void FlutterWindow::Open() {
  start_in_tray_ = false;
  HWND window = GetHandle();
  ::ShowWindow(window, ::IsIconic(window) ? SW_RESTORE : SW_SHOW);
  ::SetForegroundWindow(window);
}

void FlutterWindow::SetFullScreen(bool on) {
  HWND window = GetHandle();
  if (on == full_screen_ || !window) {
    return;
  }
  if (on) {
    MONITORINFO monitor = {sizeof(MONITORINFO)};
    if (!::GetWindowPlacement(window, &placement_) ||
        !::GetMonitorInfo(::MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST),
                          &monitor)) {
      return;
    }
    style_ = ::GetWindowLongPtr(window, GWL_STYLE);
    ::SetWindowLongPtr(window, GWL_STYLE, style_ & ~WS_OVERLAPPEDWINDOW);
    const RECT& area = monitor.rcMonitor;
    ::SetWindowPos(window, HWND_TOP, area.left, area.top,
                   area.right - area.left, area.bottom - area.top,
                   SWP_NOOWNERZORDER | SWP_FRAMECHANGED);
  } else {
    // The window may have been hidden or minimized since, which the old style
    // does not know.
    const LONG_PTR now = ::GetWindowLongPtr(window, GWL_STYLE);
    ::SetWindowLongPtr(window, GWL_STYLE, now | (style_ & WS_OVERLAPPEDWINDOW));
    if (now & WS_VISIBLE) {
      ::SetWindowPlacement(window, &placement_);
    }
    ::SetWindowPos(window, nullptr, 0, 0, 0, 0,
                   SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER |
                       SWP_FRAMECHANGED);
  }
  full_screen_ = on;
}

void FlutterWindow::SetIdle(bool idle) {
  if (!flutter_controller_ || idle == idle_) {
    return;
  }
  HWND view = flutter_controller_->view()->GetNativeWindow();
  if (idle) {
    idle_ = ::KillTimer(view, kGestureTimer);
  } else {
    ::SetTimer(view, kGestureTimer, kGestureTimerMs, nullptr);
    idle_ = false;
  }
}

LRESULT
FlutterWindow::MessageHandler(HWND hwnd, UINT const message,
                              WPARAM const wparam,
                              LPARAM const lparam) noexcept {
  if (tray_ && tray_->HandleMessage(message, wparam, lparam)) {
    return 0;
  }
  if (message == WM_CLOSE && !quitting_ && tray_ && tray_->shown()) {
    ::ShowWindow(hwnd, SW_HIDE);
    return 0;
  }
  // Windows shuts down, or an installer wants to replace the app.
  if (message == WM_ENDSESSION && wparam) {
    quitting_ = true;
    if (lparam & ENDSESSION_CLOSEAPP) {
      ::PostMessage(hwnd, WM_CLOSE, 0, 0);
    }
  }
  if (message == WM_WINDOWPOSCHANGED) {
    const UINT flags = reinterpret_cast<const WINDOWPOS*>(lparam)->flags;
    if (flags & (SWP_SHOWWINDOW | SWP_HIDEWINDOW)) {
      SetIdle(flags & SWP_HIDEWINDOW);
    }
  }
  if (message == WM_COPYDATA && HandleOpenFile(lparam)) {
    return TRUE;
  }

  // Give Flutter, including plugins, an opportunity to handle window messages.
  if (flutter_controller_) {
    std::optional<LRESULT> result =
        flutter_controller_->HandleTopLevelWindowProc(hwnd, message, wparam,
                                                      lparam);
    if (result) {
      return *result;
    }
  }

  switch (message) {
    case WM_FONTCHANGE:
      flutter_controller_->engine()->ReloadSystemFonts();
      break;
  }

  return Win32Window::MessageHandler(hwnd, message, wparam, lparam);
}
