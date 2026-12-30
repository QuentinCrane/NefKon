Unicode true
RequestExecutionLevel user
ManifestDPIAware true
!include "MUI2.nsh"
!include "x64.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\NefKon-"
!define EDITION_KEY "${KEY}${EDITION}"
Name "NefKon (${EDITION_TITLE})"
Caption "NefKon ${VERSION}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\NefKon-${EDITION}"
InstallDirRegKey HKCU "${EDITION_KEY}" "InstallLocation"
SetCompressor /SOLID lzma
AllowSkipFiles off
ShowInstDetails show
ShowUninstDetails show
SetFont "Microsoft YaHei UI" 9
VIProductVersion "${NUMERIC}"
VIAddVersionKey "ProductName" "NefKon"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "QuentinCrane"
VIAddVersionKey "FileDescription" "NefKon ${EDITION_TITLE} Setup (x64)"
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

Function .onInit
  ${IfNot} ${RunningX64}
    SetErrorLevel 10
    Abort
  ${EndIf}
  SetShellVarContext current
  StrCpy $Isolated "0"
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
  ; Either empty directory, or an existing matching edition install marker.
  ${If} ${FileExists} "$INSTDIR\edition-${EDITION}.txt"
    Return
  ${EndIf}
  FindFirst $0 $1 "$INSTDIR\*"
  ${While} $1 != ""
    ${If} $1 != "."
    ${AndIf} $1 != ".."
      FindClose $0
      MessageBox MB_ICONSTOP "请选择空目录，避免覆盖其他程序。" /SD IDOK
      SetErrorLevel 14
      Abort
    ${EndIf}
    FindNext $0 $1
  ${EndWhile}
  FindClose $0
FunctionEnd

!macro AssertEditorClosed
  ${If} ${FileExists} "$INSTDIR\nefkon.exe"
    System::Call 'kernel32::CreateFileW(w "$INSTDIR\nefkon.exe", i 0x40000000, i 0, p 0, i 3, i 0, p 0) p .r1'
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
  !insertmacro AssertEditorClosed
  SetOutPath "$INSTDIR"
  SetOverwrite on
  File "${PAYLOAD}\nefkon.exe"
  File "${PAYLOAD}\nefkon-lab.exe"
  File "${PAYLOAD}\LOCAL_PROVIDER.md"
  File "${PAYLOAD}\Build-Local-Provider.ps1"
  File "${PAYLOAD}\ThirdPartyNotices.txt"
  File "${PAYLOAD}\RELEASE-READINESS.md"
  File "${PAYLOAD}\checksums.json"
  File "${PAYLOAD}\edition-${EDITION}.txt"
!ifdef PRIVATE_PROVIDER
  File "${PAYLOAD}\nefkon-private-provider.toml"
!endif
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  ${If} $Isolated != "1"
    WriteRegStr HKCU "${EDITION_KEY}" "DisplayName" "NefKon (${EDITION_TITLE})"
    WriteRegStr HKCU "${EDITION_KEY}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${EDITION_KEY}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${EDITION_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
    WriteRegStr HKCU "${EDITION_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
    WriteRegStr HKCU "${EDITION_KEY}" "DisplayIcon" "$INSTDIR\nefkon.exe"
    WriteRegDWORD HKCU "${EDITION_KEY}" "NoModify" 1
    WriteRegDWORD HKCU "${EDITION_KEY}" "NoRepair" 1
    CreateShortCut "$SMPROGRAMS\NefKon-${EDITION}.lnk" "$INSTDIR\nefkon.exe"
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
  ${IfNot} ${FileExists} "$INSTDIR\edition-${EDITION}.txt"
    SetErrorLevel 16
    Abort
  ${EndIf}
  !insertmacro AssertEditorClosed
  Delete "$INSTDIR\nefkon.exe"
  Delete "$INSTDIR\nefkon-lab.exe"
  Delete "$INSTDIR\LOCAL_PROVIDER.md"
  Delete "$INSTDIR\Build-Local-Provider.ps1"
  Delete "$INSTDIR\ThirdPartyNotices.txt"
  Delete "$INSTDIR\RELEASE-READINESS.md"
  Delete "$INSTDIR\checksums.json"
!ifdef PRIVATE_PROVIDER
  Delete "$INSTDIR\nefkon-private-provider.toml"
!endif
  Delete "$INSTDIR\edition-${EDITION}.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  ${If} $Isolated != "1"
    Delete "$SMPROGRAMS\NefKon-${EDITION}.lnk"
    DeleteRegKey HKCU "${EDITION_KEY}"
  ${EndIf}
  SetErrorLevel 0
SectionEnd
