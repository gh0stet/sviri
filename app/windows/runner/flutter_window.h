#ifndef RUNNER_FLUTTER_WINDOW_H_
#define RUNNER_FLUTTER_WINDOW_H_

#include <flutter/dart_project.h>
#include <flutter/encodable_value.h>
#include <flutter/flutter_view_controller.h>
#include <flutter/method_channel.h>

#include <memory>

#include "tray.h"
#include "win32_window.h"

// A window that does nothing but host a Flutter view.
class FlutterWindow : public Win32Window {
 public:
  // Creates a new FlutterWindow hosting a Flutter view running |project|. With
  // |start_in_tray|, only the icon in the tray shows at first.
  FlutterWindow(const flutter::DartProject& project, bool start_in_tray);
  virtual ~FlutterWindow();

 protected:
  // Win32Window:
  bool OnCreate() override;
  void OnDestroy() override;
  LRESULT MessageHandler(HWND window, UINT const message, WPARAM const wparam,
                         LPARAM const lparam) noexcept override;

 private:
  using Call = flutter::MethodCall<flutter::EncodableValue>;
  using Result = flutter::MethodResult<flutter::EncodableValue>;

  // Calls from lib/src/desktop/tray.dart.
  void OnCall(const Call& call, std::unique_ptr<Result> result);
  void OnTrayCommand(Tray::Command command);

  // Brings the window to the front, also out of the tray.
  void Open();

  // Uses as little of the processor as possible while the window is hidden.
  void SetIdle(bool idle);

  // The project to run.
  flutter::DartProject project_;

  // The Flutter instance hosted by this window.
  std::unique_ptr<flutter::FlutterViewController> flutter_controller_;

  std::unique_ptr<flutter::MethodChannel<flutter::EncodableValue>> channel_;
  std::unique_ptr<Tray> tray_;
  bool start_in_tray_;

  // Closing the window ends the app, even with the icon in the tray.
  bool quitting_ = false;
  bool idle_ = false;
};

#endif  // RUNNER_FLUTTER_WINDOW_H_
