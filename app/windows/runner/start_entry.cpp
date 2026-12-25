#include "start_entry.h"

#include <windows.h>

#include <string>

namespace {
constexpr const wchar_t kRunKey[] =
    L"Software\\Microsoft\\Windows\\CurrentVersion\\Run";
// Where the Task Manager and the settings of Windows keep what the user has
// turned off there.
constexpr const wchar_t kApprovedKey[] =
    L"Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved"
    L"\\Run";
constexpr const wchar_t kName[] = L"Music";

// The path of this program in quotes, or nothing if it is too long.
std::wstring QuotedPath() {
  wchar_t path[1024];
  DWORD length = ::GetModuleFileNameW(nullptr, path, ARRAYSIZE(path));
  if (length == 0 || length == ARRAYSIZE(path)) {
    return L"";
  }
  return L"\"" + std::wstring(path, length) + L"\"";
}

bool TurnedOffInTaskManager() {
  BYTE state[12] = {};
  DWORD size = sizeof(state);
  LSTATUS result = ::RegGetValueW(HKEY_CURRENT_USER, kApprovedKey, kName,
                                  RRF_RT_REG_BINARY, nullptr, state, &size);
  // Even numbers mean on.
  return result == ERROR_SUCCESS && size > 0 && (state[0] & 1) != 0;
}

bool DeleteValue(const wchar_t* key) {
  LSTATUS result = ::RegDeleteKeyValueW(HKEY_CURRENT_USER, key, kName);
  return result == ERROR_SUCCESS || result == ERROR_FILE_NOT_FOUND;
}
}  // namespace

bool StartsWithWindows() {
  wchar_t command[2048];
  DWORD size = sizeof(command);
  if (::RegGetValueW(HKEY_CURRENT_USER, kRunKey, kName, RRF_RT_REG_SZ, nullptr,
                     command, &size) != ERROR_SUCCESS) {
    return false;
  }
  std::wstring path = QuotedPath();
  return !path.empty() &&
         ::_wcsnicmp(command, path.c_str(), path.size()) == 0 &&
         !TurnedOffInTaskManager();
}

bool SetStartWithWindows(bool start, bool in_tray) {
  if (!start) {
    return DeleteValue(kRunKey) && DeleteValue(kApprovedKey);
  }
  std::wstring command = QuotedPath();
  if (command.empty()) {
    return false;
  }
  if (in_tray) {
    command = command + L" " + kTrayArgument;
  }
  DWORD size = static_cast<DWORD>((command.size() + 1) * sizeof(wchar_t));
  return ::RegSetKeyValueW(HKEY_CURRENT_USER, kRunKey, kName, REG_SZ,
                           command.c_str(), size) == ERROR_SUCCESS &&
         DeleteValue(kApprovedKey);
}
