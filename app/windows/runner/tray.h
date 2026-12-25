#ifndef RUNNER_TRAY_H_
#define RUNNER_TRAY_H_

#include <windows.h>

#include <functional>
#include <string>

// The icon next to the clock, with a menu that controls playback.
class Tray {
 public:
  enum class Command { kOpen = 1, kToggle, kNext, kPrevious, kQuit };

  // Messages of the icon go to |window|, which passes them to HandleMessage.
  Tray(HWND window, HICON icon, std::function<void(Command)> on_command);
  ~Tray();

  Tray(const Tray&) = delete;
  Tray& operator=(const Tray&) = delete;

  void SetEnabled(bool enabled);
  bool enabled() const { return enabled_; }

  // Whether the user can see the icon. Without it, a hidden window would be out
  // of reach.
  bool shown() const { return shown_; }

  // |title| is the current song, or empty.
  void SetState(const std::wstring& title, bool playing);

  // Returns whether the message was about the icon.
  bool HandleMessage(UINT message, WPARAM wparam, LPARAM lparam);

 private:
  void Add();
  void Remove();
  void OpenMenu(int x, int y);
  NOTIFYICONDATAW Data() const;

  HWND window_;
  HICON icon_;
  std::function<void(Command)> on_command_;

  // Sent to all windows when the taskbar starts, also after a crash.
  UINT taskbar_created_;
  bool enabled_ = false;
  bool shown_ = false;
  bool playing_ = false;
  std::wstring title_;
};

#endif  // RUNNER_TRAY_H_
