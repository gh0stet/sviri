#include "tray.h"

#include <shellapi.h>
#include <strsafe.h>
#include <windowsx.h>

namespace {
constexpr UINT kIconMessage = WM_APP + 1;
constexpr UINT kIconId = 1;
constexpr UINT_PTR kRetryTimer = 0x7247;
constexpr UINT kRetryMs = 2000;
}  // namespace

Tray::Tray(HWND window, HICON icon, std::function<void(Command)> on_command)
    : window_(window),
      icon_(icon),
      on_command_(std::move(on_command)),
      taskbar_created_(::RegisterWindowMessageW(L"TaskbarCreated")) {}

Tray::~Tray() { SetEnabled(false); }

void Tray::SetEnabled(bool enabled) {
  if (enabled == enabled_) {
    return;
  }
  enabled_ = enabled;
  if (enabled) {
    Add();
  } else {
    Remove();
  }
}

void Tray::SetState(const std::wstring& title, bool playing) {
  title_ = title;
  playing_ = playing;
  if (shown_) {
    NOTIFYICONDATAW data = Data();
    ::Shell_NotifyIconW(NIM_MODIFY, &data);
  }
}

NOTIFYICONDATAW Tray::Data() const {
  NOTIFYICONDATAW data = {};
  data.cbSize = sizeof(data);
  data.hWnd = window_;
  data.uID = kIconId;
  data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
  data.uCallbackMessage = kIconMessage;
  data.hIcon = icon_;
  // Cuts off what does not fit.
  ::StringCchCopyW(data.szTip, ARRAYSIZE(data.szTip),
                   title_.empty() ? L"Music" : title_.c_str());
  return data;
}

void Tray::Add() {
  NOTIFYICONDATAW data = Data();
  // While Windows starts, the taskbar can be too busy to answer, and has the
  // icon even so.
  shown_ = ::Shell_NotifyIconW(NIM_ADD, &data) ||
           ::Shell_NotifyIconW(NIM_MODIFY, &data);
  if (!shown_) {
    ::SetTimer(window_, kRetryTimer, kRetryMs, nullptr);
    return;
  }
  ::KillTimer(window_, kRetryTimer);
  data.uVersion = NOTIFYICON_VERSION_4;
  ::Shell_NotifyIconW(NIM_SETVERSION, &data);
}

void Tray::Remove() {
  ::KillTimer(window_, kRetryTimer);
  NOTIFYICONDATAW data = Data();
  ::Shell_NotifyIconW(NIM_DELETE, &data);
  shown_ = false;
}

bool Tray::HandleMessage(UINT message, WPARAM wparam, LPARAM lparam) {
  if (!enabled_) {
    return false;
  }
  if (message == taskbar_created_ ||
      (message == WM_TIMER && wparam == kRetryTimer)) {
    Add();
    return true;
  }
  if (message != kIconMessage) {
    return false;
  }
  switch (LOWORD(lparam)) {
    case NIN_SELECT:
    case NIN_KEYSELECT:
      on_command_(Command::kOpen);
      break;
    case WM_CONTEXTMENU:
      OpenMenu(GET_X_LPARAM(wparam), GET_Y_LPARAM(wparam));
      break;
  }
  return true;
}

void Tray::OpenMenu(int x, int y) {
  HMENU menu = ::CreatePopupMenu();
  if (!menu) {
    return;
  }
  auto add = [menu](Command command, const wchar_t* text) {
    ::AppendMenuW(menu, MF_STRING, static_cast<UINT_PTR>(command), text);
  };
  add(Command::kToggle, playing_ ? L"Pause" : L"Play");
  add(Command::kNext, L"Next");
  add(Command::kPrevious, L"Previous");
  ::AppendMenuW(menu, MF_SEPARATOR, 0, nullptr);
  add(Command::kOpen, L"Open Music");
  add(Command::kQuit, L"Quit");
  // What a click on the icon does.
  ::SetMenuDefaultItem(menu, static_cast<UINT>(Command::kOpen), FALSE);

  // Without the two lines around it, the menu stays open when the user clicks
  // somewhere else.
  ::SetForegroundWindow(window_);
  UINT chosen = ::TrackPopupMenuEx(
      menu,
      TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON |
          (::GetSystemMetrics(SM_MENUDROPALIGNMENT) ? TPM_RIGHTALIGN
                                                    : TPM_LEFTALIGN),
      x, y, window_, nullptr);
  ::PostMessageW(window_, WM_NULL, 0, 0);
  ::DestroyMenu(menu);
  if (chosen != 0) {
    on_command_(static_cast<Command>(chosen));
  }
}
