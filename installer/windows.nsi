Unicode True

!ifndef APP_VERSION
  !define APP_VERSION "1.3.0"
!endif
!ifndef SOURCE_DIR
  !define SOURCE_DIR "dist\windows"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "dist\TuneRust-Setup.exe"
!endif
!ifndef ICON_PATH
  !define ICON_PATH "src-tauri\icons\icon.ico"
!endif

Name "TuneRust"
Caption "TuneRust ${APP_VERSION} Setup"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\TuneRust"
InstallDirRegKey HKCU "Software\TuneRust" "InstallDir"
RequestExecutionLevel user
Icon "${ICON_PATH}"
UninstallIcon "${ICON_PATH}"

Page directory
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

Section "Install TuneRust"
  SetOutPath "$INSTDIR"
  File /r "${SOURCE_DIR}\*.*"

  WriteRegStr HKCU "Software\TuneRust" "InstallDir" "$INSTDIR"
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  CreateShortcut "$DESKTOP\TuneRust.lnk" "$INSTDIR\TuneRust.exe" "" "$INSTDIR\TuneRust.ico" 0
  CreateDirectory "$SMPROGRAMS\TuneRust"
  CreateShortcut "$SMPROGRAMS\TuneRust\TuneRust.lnk" "$INSTDIR\TuneRust.exe" "" "$INSTDIR\TuneRust.ico" 0
  CreateShortcut "$SMPROGRAMS\TuneRust\Uninstall TuneRust.lnk" "$INSTDIR\Uninstall.exe" "" "$INSTDIR\TuneRust.ico" 0

  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TuneRust" "DisplayName" "TuneRust"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TuneRust" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TuneRust" "Publisher" "TuneRust"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TuneRust" "DisplayIcon" "$INSTDIR\TuneRust.ico"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TuneRust" "UninstallString" "$\"$INSTDIR\Uninstall.exe$\""
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TuneRust" "InstallLocation" "$INSTDIR"
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TuneRust" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TuneRust" "NoRepair" 1
SectionEnd

Section "Uninstall"
  Delete "$DESKTOP\TuneRust.lnk"
  RMDir /r "$SMPROGRAMS\TuneRust"
  RMDir /r "$INSTDIR"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TuneRust"
  DeleteRegKey HKCU "Software\TuneRust"
SectionEnd
