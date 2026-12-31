Unicode true
RequestExecutionLevel user
ManifestDPIAware true
!include "MUI2.nsh"
!include "x64.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\NefKon"
!define EDITION_KEY "${KEY}"
Name "NefKon"
Caption "NefKon ${VERSION}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\NefKon"
InstallDirRegKey HKCU "${EDITION_KEY}" "InstallLocation"
SetCompressor /SOLID lzma
AllowSkipFiles off
SilentInstall silent
ShowInstDetails show
ShowUninstDetails show
SetFont "Microsoft YaHei UI" 9
VIProductVersion "${NUMERIC}"
VIAddVersionKey "ProductName" "NefKon"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "QuentinCrane"
VIAddVersionKey "FileDescription" "NefKon Setup (x64)"
!define MUI_ICON "nefkon.ico"
!define MUI_UNICON "nefkon.ico"
Icon "nefkon.ico"
UninstallIcon "nefkon.ico"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"
Var Isolated
Var Existing

Function .onInit
  ${IfNot} ${RunningX64}
    SetErrorLevel 10
    Abort
  ${EndIf}
  SetShellVarContext current
  StrCpy $Isolated "0"
  ReadRegStr $Existing HKCU "${KEY}" "InstallLocation"
  ${If} $Existing == ""
    ReadRegStr $Existing HKCU "${KEY}-public" "InstallLocation"
  ${EndIf}
  ${If} $Existing == ""
    ReadRegStr $Existing HKCU "${KEY}-private" "InstallLocation"
  ${EndIf}
  ${If} $Existing == ""
    ReadRegStr $Existing HKCU "${KEY}Preview" "InstallLocation"
  ${EndIf}
  ${IfNot} ${FileExists} "$Existing\nefkon.exe"
    StrCpy $Existing ""
  ${EndIf}
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/ISOLATED" $1
  ${IfNot} ${Errors}
    StrCpy $Isolated "1"
    ${GetFileName} "$INSTDIR" $0
    StrCpy $0 $0 20
    ${If} $0 != "NefKon-edition-test-"
      SetErrorLevel 11
      Abort
    ${EndIf}
  ${EndIf}
FunctionEnd

Function ValidateInstallDirectory
  ${If} $INSTDIR == ""
    SetErrorLevel 12
    Abort
  ${EndIf}
  ${If} $Isolated == "1"
    ${GetFileName} "$INSTDIR" $0
    StrCpy $0 $0 20
    ${If} $0 != "NefKon-edition-test-"
      SetErrorLevel 13
      Abort
    ${EndIf}
  ${EndIf}
  ${If} $Isolated != "1"
    ${If} $Existing != ""
      ${If} $Existing != $INSTDIR
        SetErrorLevel 12
        Abort
      ${EndIf}
      Return
    ${EndIf}
  ${EndIf}
  ${If} ${FileExists} "$INSTDIR\edition-unified.txt"
  ${OrIf} ${FileExists} "$INSTDIR\edition-public.txt"
  ${OrIf} ${FileExists} "$INSTDIR\edition-private.txt"
    Return
  ${EndIf}
  FindFirst $0 $1 "$INSTDIR\*"
  ${While} $1 != ""
    ${If} $1 != "."
    ${AndIf} $1 != ".."
    ${AndIf} $1 != "nefkon-private-provider.toml"
      FindClose $0
      MessageBox MB_ICONSTOP "请选择空安装目录，避免覆盖其他文件。" /SD IDOK
      SetErrorLevel 14
      Abort
    ${EndIf}
    FindNext $0 $1
  ${EndWhile}
  FindClose $0
FunctionEnd

!macro AssertEditorClosed NAME
  ${If} ${FileExists} "$INSTDIR\${NAME}"
    System::Call 'kernel32::CreateFileW(w "$INSTDIR\${NAME}", i 0x40000000, i 0, p 0, i 3, i 0, p 0) p .r1'
    ${If} $1 == -1
      SetErrorLevel 17
      MessageBox MB_ICONSTOP "请先关闭正在运行的 NefKon 编辑器。" /SD IDOK
      Abort
    ${EndIf}
    System::Call 'kernel32::CloseHandle(p r1)'
  ${EndIf}
!macroend
Section "NefKon"
  Call ValidateInstallDirectory
  !insertmacro AssertEditorClosed "nefkon.exe"
  !insertmacro AssertEditorClosed "nefkon-lab.exe"
  SetOutPath "$INSTDIR"
  SetOverwrite on
  File "${PAYLOAD}\nefkon.exe"
  File "${PAYLOAD}\nefkon-lab.exe"
  File "${PAYLOAD}\LOCAL_PROVIDER.md"
  File "${PAYLOAD}\Build-Local-Provider.ps1"
  File "${PAYLOAD}\ThirdPartyNotices.txt"
  File "${PAYLOAD}\RELEASE-READINESS.md"
  File "${PAYLOAD}\checksums.json"
  File "${PAYLOAD}\edition-unified.txt"
  Delete "$INSTDIR\edition-public.txt"
  Delete "$INSTDIR\edition-private.txt"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  ${If} $Isolated != "1"
    WriteRegStr HKCU "${EDITION_KEY}" "DisplayName" "NefKon (x64)"
    WriteRegStr HKCU "${EDITION_KEY}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${EDITION_KEY}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${EDITION_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
    WriteRegStr HKCU "${EDITION_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
    WriteRegStr HKCU "${EDITION_KEY}" "DisplayIcon" "$INSTDIR\nefkon.exe"
    WriteRegDWORD HKCU "${EDITION_KEY}" "NoModify" 1
    WriteRegDWORD HKCU "${EDITION_KEY}" "NoRepair" 1
    CreateShortCut "$SMPROGRAMS\NefKon.lnk" "$INSTDIR\nefkon.exe"
    ReadRegStr $0 HKCU "${KEY}-public" "InstallLocation"
    ${If} $0 == $INSTDIR
      DeleteRegKey HKCU "${KEY}-public"
      Delete "$SMPROGRAMS\NefKon-public.lnk"
    ${EndIf}
    ReadRegStr $0 HKCU "${KEY}-private" "InstallLocation"
    ${If} $0 == $INSTDIR
      DeleteRegKey HKCU "${KEY}-private"
      Delete "$SMPROGRAMS\NefKon-private.lnk"
    ${EndIf}
  ${EndIf}
  SetErrorLevel 0
SectionEnd

Function un.onInit
  SetShellVarContext current
  StrCpy $Isolated "0"
  ${un.GetParameters} $0
  ClearErrors
  ${un.GetOptions} $0 "/ISOLATED" $1
  ${IfNot} ${Errors}
    StrCpy $Isolated "1"
    ${un.GetFileName} "$INSTDIR" $0
    StrCpy $0 $0 20
    ${If} $0 != "NefKon-edition-test-"
      SetErrorLevel 15
      Abort
    ${EndIf}
  ${EndIf}
FunctionEnd

Section "Uninstall"
  ${IfNot} ${FileExists} "$INSTDIR\edition-unified.txt"
    SetErrorLevel 16
    Abort
  ${EndIf}
  ${If} $Isolated != "1"
    ReadRegStr $0 HKCU "${EDITION_KEY}" "InstallLocation"
    ${If} $0 != $INSTDIR
      SetErrorLevel 16
      Abort
    ${EndIf}
  ${EndIf}
  !insertmacro AssertEditorClosed "nefkon.exe"
  !insertmacro AssertEditorClosed "nefkon-lab.exe"
  Delete "$INSTDIR\nefkon.exe"
  Delete "$INSTDIR\nefkon-lab.exe"
  Delete "$INSTDIR\LOCAL_PROVIDER.md"
  Delete "$INSTDIR\Build-Local-Provider.ps1"
  Delete "$INSTDIR\ThirdPartyNotices.txt"
  Delete "$INSTDIR\RELEASE-READINESS.md"
  Delete "$INSTDIR\checksums.json"
  ; Keep pre-existing local manifest/runtime and user settings.
  Delete "$INSTDIR\edition-unified.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  ${If} $Isolated != "1"
    Delete "$SMPROGRAMS\NefKon.lnk"
    DeleteRegKey HKCU "${EDITION_KEY}"
  ${EndIf}
  SetErrorLevel 0
SectionEnd
