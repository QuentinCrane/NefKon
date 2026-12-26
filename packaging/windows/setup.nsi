Unicode true
RequestExecutionLevel user
ManifestDPIAware true
!include "MUI2.nsh"
!include "x64.nsh"
SilentInstall silent
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\NefKonPreview"
Name "NefKon Preview"
Caption "NefKon"
BrandingText "NefKon  ·  Windows x64"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\NefKon Preview"
InstallDirRegKey HKCU "${KEY}" "InstallLocation"
SetCompressor /SOLID lzma
AllowSkipFiles off
SetFont "Microsoft YaHei UI" 9
VIProductVersion "${NUMERIC}"
VIAddVersionKey "ProductName" "NefKon"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "QuentinCrane"
VIAddVersionKey "FileDescription" "NefKon Preview Setup (x64)"
VIAddVersionKey "LegalCopyright" "Copyright (c) QuentinCrane"
!define MUI_ICON "nefkon.ico"
!define MUI_UNICON "nefkon.ico"
Var Existing
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "需要 64 位 Windows。" /SD IDOK
    Abort
  ${EndIf}
  SetShellVarContext current
  ReadRegStr $Existing HKCU "${KEY}" "InstallLocation"
FunctionEnd

Function CheckDirectory
  ; The host validates the absolute path before starting this package.
  ${If} $INSTDIR == ""
    SetErrorLevel 10
    Abort
  ${EndIf}
  ${If} $Existing != ""
    ${If} $Existing != $INSTDIR
      SetErrorLevel 12
      Abort
    ${EndIf}
    Return
  ${EndIf}
  FindFirst $0 $1 "$INSTDIR\*"
  ${While} $1 != ""
    ${If} $1 != "."
    ${AndIf} $1 != ".."
      FindClose $0
      SetErrorLevel 11
      Abort
    ${EndIf}
    FindNext $0 $1
  ${EndWhile}
  FindClose $0
  ClearErrors
FunctionEnd

; Probe before changing any files. Do not close a running editor.
!macro CheckClosed NAME
  ${If} ${FileExists} "$INSTDIR\${NAME}"
    ; A process that has just closed can still hold its executable briefly.
    StrCpy $3 10
    ${While} $3 > 0
      System::Call 'kernel32::CreateFileW(w "$INSTDIR\${NAME}", i 0x40000000, i 0, p 0, i 3, i 0, p 0) p .r1'
      ${If} $1 != -1
        ${ExitWhile}
      ${EndIf}
      IntOp $3 $3 - 1
      Sleep 150
    ${EndWhile}
    ${If} $1 = -1
      MessageBox MB_ICONSTOP "请关闭 ${NAME} 后重试。" /SD IDOK
      SetErrorLevel 32
      Abort
    ${EndIf}
    System::Call 'kernel32::CloseHandle(p r1)'
  ${EndIf}
!macroend

Section
  Call CheckDirectory
  !insertmacro CheckClosed "nefkon.exe"
  ; Preview 1–15 bundled the CLI and a second Start menu shortcut.
  ReadRegStr $0 HKCU "${KEY}" "DisplayVersion"
  StrCpy $1 $0 14
  StrCpy $2 $0 "" 14
  ${If} $Existing != ""
  ${AndIf} $1 == "0.1.0-preview."
  ${AndIf} $2 > 0
  ${AndIf} $2 < 16
    !insertmacro CheckClosed "nefkon-lab.exe"
    Delete "$INSTDIR\nefkon-lab.exe"
    Delete "$INSTDIR\QuickStart.txt"
    Delete "$SMPROGRAMS\NefKon Preview\快速上手.lnk"
  ${EndIf}
  SetOutPath "$INSTDIR"
  File "${PAYLOAD}\nefkon.exe"
  File "${PAYLOAD}\ThirdPartyNotices.txt"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateDirectory "$SMPROGRAMS\NefKon Preview"
  CreateShortcut "$SMPROGRAMS\NefKon Preview\NefKon.lnk" "$INSTDIR\nefkon.exe"
  WriteRegStr HKCU "${KEY}" "DisplayName" "NefKon Preview (x64)"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\nefkon.exe,0"
  WriteRegStr HKCU "${KEY}" "Publisher" "QuentinCrane"
  WriteRegStr HKCU "${KEY}" "URLInfoAbout" "https://github.com/QuentinCrane/NefKon"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
  WriteRegDWORD HKCU "${KEY}" "EstimatedSize" ${KIB}
SectionEnd

Section "Uninstall"
  SetShellVarContext current
  ReadRegStr $0 HKCU "${KEY}" "InstallLocation"
  ${If} $0 != $INSTDIR
    Abort
  ${EndIf}
  !insertmacro CheckClosed "nefkon.exe"
  ClearErrors
  Delete "$INSTDIR\nefkon.exe"
  IfErrors 0 closed
    MessageBox MB_ICONSTOP "请退出 NefKon 后重试卸载。" /SD IDOK
    Abort
  closed:
  Delete "$INSTDIR\ThirdPartyNotices.txt"
  Delete "$SMPROGRAMS\NefKon Preview\NefKon.lnk"
  RMDir "$SMPROGRAMS\NefKon Preview"
  DeleteRegKey HKCU "${KEY}"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
