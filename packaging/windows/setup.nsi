Unicode true
RequestExecutionLevel user
ManifestDPIAware true
!include "MUI2.nsh"
!include "x64.nsh"
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\NefKonPreview"
!define URL "https://github.com/QuentinCrane/NefKon"
Name "NefKon Preview"
BrandingText "NefKon   /   RAW PHOTO WORKSPACE"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\NefKon Preview"
InstallDirRegKey HKCU "${KEY}" "InstallLocation"
SetCompressor /SOLID lzma
VIProductVersion "${NUMERIC}"
VIAddVersionKey "ProductName" "NefKon"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "QuentinCrane"
VIAddVersionKey "FileDescription" "NefKon Preview Setup (x64)"
VIAddVersionKey "LegalCopyright" "Copyright (c) QuentinCrane"
!define MUI_ICON "nefkon.ico"
!define MUI_UNICON "nefkon.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "wizard.bmp"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "wizard.bmp"
!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TITLE "安装 NefKon Preview"
!define MUI_WELCOMEPAGE_TEXT "选片、比较与独立 RAW 显影$\r$\nWindows x64  ·  ${VERSION}$\r$\n$\r$\n仅为当前用户安装。更新前请保存调整并退出 NefKon。$\r$\n$\r$\n本预览版以 Z30 样片验证，使用独立配方。建议先用照片副本试用。尼康旁文件只读，显影效果与 NX Studio 存在差异。"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\nefkon.exe"
!define MUI_FINISHPAGE_RUN_TEXT "启动 NefKon"
!define MUI_FINISHPAGE_SHOWREADME "$INSTDIR\QuickStart.txt"
!define MUI_FINISHPAGE_SHOWREADME_TEXT "阅读快速上手指南"
!define MUI_FINISHPAGE_SHOWREADME_NOTCHECKED
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "需要 64 位 Windows。" /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

Section
  SetShellVarContext current
  ReadRegStr $0 HKCU "${KEY}" "InstallLocation"
  ${If} $0 != ""
  ${AndIf} $0 != $INSTDIR
    MessageBox MB_ICONSTOP "已安装在 $0。要更换位置，请先卸载旧版本。" /SD IDOK
    Abort
  ${EndIf}
  ${If} $0 == ""
    IfFileExists "$INSTDIR\*.*" 0 empty
    MessageBox MB_ICONSTOP "请选择一个新的专用文件夹，以免覆盖已有文件。" /SD IDOK
    Abort
    empty:
  ${EndIf}
  SetOutPath "$INSTDIR"
  File "${PAYLOAD}\nefkon.exe"
  File "${PAYLOAD}\nefkon-lab.exe"
  File "${PAYLOAD}\QuickStart.txt"
  File "${PAYLOAD}\ThirdPartyNotices.txt"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateDirectory "$SMPROGRAMS\NefKon Preview"
  CreateShortcut "$SMPROGRAMS\NefKon Preview\NefKon.lnk" "$INSTDIR\nefkon.exe"
  CreateShortcut "$SMPROGRAMS\NefKon Preview\快速上手.lnk" "$INSTDIR\QuickStart.txt"
  WriteRegStr HKCU "${KEY}" "DisplayName" "NefKon Preview (x64)"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\nefkon.exe,0"
  WriteRegStr HKCU "${KEY}" "Publisher" "QuentinCrane"
  WriteRegStr HKCU "${KEY}" "URLInfoAbout" "${URL}"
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
  ClearErrors
  Delete "$INSTDIR\nefkon.exe"
  Delete "$INSTDIR\nefkon-lab.exe"
  IfErrors 0 closed
    MessageBox MB_ICONSTOP "请退出 NefKon 后重试卸载。" /SD IDOK
    Abort
  closed:
  Delete "$INSTDIR\QuickStart.txt"
  Delete "$INSTDIR\ThirdPartyNotices.txt"
  Delete "$SMPROGRAMS\NefKon Preview\NefKon.lnk"
  Delete "$SMPROGRAMS\NefKon Preview\快速上手.lnk"
  RMDir "$SMPROGRAMS\NefKon Preview"
  DeleteRegKey HKCU "${KEY}"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
