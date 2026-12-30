!ifndef APP_NAME
  !define APP_NAME "projets"
!endif
!ifndef APP_VERSION
  !define APP_VERSION "0.1.0"
!endif
!ifndef EXE_NAME
  !define EXE_NAME "${APP_NAME}.exe"
!endif
!ifndef BIN_PATH
  !define BIN_PATH "target/x86_64-pc-windows-gnu/release/${EXE_NAME}"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "dist/Setup-${APP_NAME}-${APP_VERSION}.exe"
!endif

Name "${APP_NAME} ${APP_VERSION}"
OutFile "${OUT_FILE}"
InstallDir "$PROGRAMFILES64\${APP_NAME}"
RequestExecutionLevel admin

Page directory
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

Section "Installer"
  SetOutPath "$INSTDIR"
  File "${BIN_PATH}"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\${APP_NAME}.lnk" "$INSTDIR\${EXE_NAME}"
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\${EXE_NAME}"
  Delete "$INSTDIR\Uninstall.exe"
  Delete "$SMPROGRAMS\${APP_NAME}.lnk"
  RMDir "$INSTDIR"
SectionEnd
