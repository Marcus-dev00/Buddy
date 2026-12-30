; Buddy v2 NSIS Per-User Installer
; Supports normal interactive install AND seamless silent/passive upgrades from:
;   - Buddy v0.x (Tauri `installMode: "passive"` invoking `/P /R` or `/UPDATE`)
;   - Buddy v2.x built-in updater invoking `/P /R`
; NEVER touches user data in `$LOCALAPPDATA\Buddy` (db, config, prompts, screenshots).

Unicode True
SetCompressor /SOLID lzma

!ifndef PRODUCT_VERSION
  !define PRODUCT_VERSION "2.0.1"
!endif
!ifndef EXE_PATH
  !define EXE_PATH "..\target\release\buddy.exe"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "..\dist\Buddy_${PRODUCT_VERSION}_x64-setup.exe"
!endif

!define PRODUCT_NAME "Buddy"
!define PRODUCT_PUBLISHER "Marcus"
!define PRODUCT_WEB_SITE "https://buddy-companion.expense-app.workers.dev"
!define PRODUCT_REG_KEY "Software\Buddy"
!define PRODUCT_UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Buddy"

Name "${PRODUCT_NAME} ${PRODUCT_VERSION}"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\Buddy"
InstallDirRegKey HKCU "${PRODUCT_REG_KEY}" "InstallDir"
RequestExecutionLevel user
ShowInstDetails nevershow
ShowUnInstDetails nevershow
BrandingText "Buddy v${PRODUCT_VERSION} · Pure Rust"

!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"

!define MUI_ICON "..\res\buddy.ico"
!define MUI_UNICON "..\res\buddy.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\buddy.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Launch Buddy"

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "SimpChinese"

VIProductVersion "${PRODUCT_VERSION}.0"
VIAddVersionKey "ProductName" "${PRODUCT_NAME}"
VIAddVersionKey "CompanyName" "${PRODUCT_PUBLISHER}"
VIAddVersionKey "FileDescription" "Buddy — Pure-Rust Native Dynamic Island for Windows"
VIAddVersionKey "FileVersion" "${PRODUCT_VERSION}"
VIAddVersionKey "ProductVersion" "${PRODUCT_VERSION}"
VIAddVersionKey "LegalCopyright" "MIT License"

Var IsUpdate
Var Relaunch
Var Params
Var FlagVal
Var OldRunCmd

Function .onInit
  StrCpy $IsUpdate 0
  StrCpy $Relaunch 0

  ${GetParameters} $Params

  ClearErrors
  ${GetOptions} $Params "/P" $FlagVal
  ${IfNot} ${Errors}
    StrCpy $IsUpdate 1
    StrCpy $Relaunch 1
    SetSilent silent
  ${EndIf}

  ClearErrors
  ${GetOptions} $Params "/UPDATE" $FlagVal
  ${IfNot} ${Errors}
    StrCpy $IsUpdate 1
    StrCpy $Relaunch 1
    SetSilent silent
  ${EndIf}

  ClearErrors
  ${GetOptions} $Params "/R" $FlagVal
  ${IfNot} ${Errors}
    StrCpy $Relaunch 1
  ${EndIf}
FunctionEnd

Section "Install" SecMain
  ; Close running Buddy v1 or v2 cleanly before replacing binaries.
  nsExec::ExecToStack 'taskkill /F /IM buddy.exe'
  Pop $0
  Pop $1
  nsExec::ExecToStack 'taskkill /F /IM Buddy.exe'
  Pop $0
  Pop $1
  Sleep 500

  ; Clean ONLY legacy v1 executable/uninstall artifacts inside `$LOCALAPPDATA\Buddy`
  ; (never delete buddy.db, config.toml, config.json, prompts\, or screenshots\).
  Delete "$LOCALAPPDATA\Buddy\Buddy.exe"
  Delete "$LOCALAPPDATA\Buddy\buddy.exe"
  Delete "$LOCALAPPDATA\Buddy\uninstall.exe"
  Delete "$LOCALAPPDATA\Buddy\WebView2Loader.dll"

  SetOutPath "$INSTDIR"
  File /oname=buddy.exe "${EXE_PATH}"
  File /nonfatal "..\README.md"
  File /nonfatal "..\README.zh-CN.md"
  File /nonfatal "..\LICENSE"

  WriteUninstaller "$INSTDIR\Uninstall.exe"

  ; Start Menu & Desktop shortcuts
  CreateDirectory "$SMPROGRAMS\Buddy"
  CreateShortcut "$SMPROGRAMS\Buddy\Buddy.lnk" "$INSTDIR\buddy.exe" "" "$INSTDIR\buddy.exe" 0
  CreateShortcut "$SMPROGRAMS\Buddy\Uninstall Buddy.lnk" "$INSTDIR\Uninstall.exe"
  CreateShortcut "$DESKTOP\Buddy.lnk" "$INSTDIR\buddy.exe" "" "$INSTDIR\buddy.exe" 0

  ; Registry metadata
  WriteRegStr HKCU "${PRODUCT_REG_KEY}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${PRODUCT_REG_KEY}" "Version" "${PRODUCT_VERSION}"

  WriteRegStr HKCU "${PRODUCT_UNINST_KEY}" "DisplayName" "${PRODUCT_NAME}"
  WriteRegStr HKCU "${PRODUCT_UNINST_KEY}" "DisplayVersion" "${PRODUCT_VERSION}"
  WriteRegStr HKCU "${PRODUCT_UNINST_KEY}" "Publisher" "${PRODUCT_PUBLISHER}"
  WriteRegStr HKCU "${PRODUCT_UNINST_KEY}" "DisplayIcon" "$INSTDIR\buddy.exe"
  WriteRegStr HKCU "${PRODUCT_UNINST_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${PRODUCT_UNINST_KEY}" "URLInfoAbout" "${PRODUCT_WEB_SITE}"
  WriteRegDWORD HKCU "${PRODUCT_UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${PRODUCT_UNINST_KEY}" "NoRepair" 1

  ; Migrate existing autostart Run entry (e.g. from v1 Tauri) to new Buddy v2 binary.
  ReadRegStr $OldRunCmd HKCU "SOFTWARE\Microsoft\Windows\CurrentVersion\Run" "Buddy"
  ${If} $OldRunCmd != ""
    WriteRegStr HKCU "SOFTWARE\Microsoft\Windows\CurrentVersion\Run" "Buddy" '"$INSTDIR\buddy.exe"'
  ${EndIf}

  ${If} $Relaunch == 1
    Exec '"$INSTDIR\buddy.exe"'
  ${EndIf}
SectionEnd

Section "Uninstall"
  nsExec::ExecToStack 'taskkill /F /IM buddy.exe'
  Pop $0
  Pop $1
  Sleep 350

  Delete "$INSTDIR\buddy.exe"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\README.zh-CN.md"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\Buddy\Buddy.lnk"
  Delete "$SMPROGRAMS\Buddy\Uninstall Buddy.lnk"
  RMDir "$SMPROGRAMS\Buddy"
  Delete "$DESKTOP\Buddy.lnk"

  DeleteRegKey HKCU "${PRODUCT_UNINST_KEY}"
  DeleteRegKey HKCU "${PRODUCT_REG_KEY}"
  DeleteRegValue HKCU "SOFTWARE\Microsoft\Windows\CurrentVersion\Run" "Buddy"
SectionEnd
