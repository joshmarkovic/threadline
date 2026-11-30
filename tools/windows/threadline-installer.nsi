Unicode true
RequestExecutionLevel user
CRCCheck force
SetCompressor /SOLID lzma
ShowInstDetails hide
ShowUninstDetails hide

!include LogicLib.nsh
!include WinVer.nsh
!include x64.nsh
!include FileFunc.nsh

!ifdef LOCAL_FIXTURE
  !define InstallFolder "Threadline Installer Test"
  !ifdef REGISTER_ACTIVITY
    !define Product "Threadline"
    !define Shortcut "Threadline Preview\Threadline.lnk"
  !else
    # Historical packaging fixtures do not contain the shortcut ownership helper.
    !define Product "${InstallFolder}"
    !define Shortcut "${Product}.lnk"
  !endif
  !define NotificationChannel Local
  !define Registration "Software\Microsoft\Windows\CurrentVersion\Uninstall\Threadline.InstallTest"
  !define History "Software\Threadline.InstallTest"
  !define MutexName "Global\Threadline.InstallTest.367F090C-C2DE-4998-8429-BBA2FDF0BD0C"
  !define StageId "367F090C-C2DE-4998-8429-BBA2FDF0BD0C"
  !define PACKAGE_PUBLISHER "Threadline local test"
!else
  !ifndef PACKAGE_PUBLISHER & PUBLISHER_PIN & PUBLISHER_VERIFIER
    !error "Supply an approved publisher, certificate fingerprint, and native Authenticode verifier."
  !endif
  !ifdef FIXTURE_FAIL_STAGING
    !error "Staging fault injection is available only for the local fixture."
  !endif
  !define Product "Threadline"
  !define InstallFolder "${Product}"
  !define Shortcut "${Product}.lnk"
  !define NotificationChannel Release
  !define Registration "Software\Microsoft\Windows\CurrentVersion\Uninstall\Threadline"
  !define History "Software\Threadline"
  !define MutexName "Global\Threadline.EF9956B0-0CA4-4139-B957-CA6F907027B6"
  !define StageId "EF9956B0-0CA4-4139-B957-CA6F907027B6"
!endif
!define Stage ".threadline-stage"

!ifdef REGISTER_ACTIVITY
  !macro StageNotificationHelper
    InitPluginsDir
    SetOutPath "$PLUGINSDIR"
    File /oname=Threadline.NotificationRegistration.exe "${ACTIVITY_HELPER}"
  !macroend
  !macro NotificationRegistration Mode Failure
    ClearErrors
    ExecWait '"$PLUGINSDIR\Threadline.NotificationRegistration.exe" ${Mode} ${NotificationChannel}' $0
    ${If} ${Errors}
      StrCpy $0 27
    ${EndIf}
    ${If} $0 != 0
      StrCpy $NotificationCode $0
      ${Switch} $0
        ${Case} 21
          StrCpy $NotificationDetail "The temporary notification snapshot or shortcut failed verification."
          ${Break}
        ${Case} 22
          StrCpy $NotificationDetail "An existing Start shortcut or notification entry belongs to another target."
          ${Break}
        ${Case} 23
        ${Case} 24
          StrCpy $NotificationDetail "Windows denied access to this user's Start menu, registry or staging folder. Check permissions or organization policy."
          ${Break}
        ${Case} 25
          StrCpy $NotificationDetail "Windows Shell could not save or verify the application shortcut."
          ${Break}
        ${Case} 26
          StrCpy $NotificationDetail "A notification staging file could not be read or written. Check available space and permissions."
          ${Break}
        ${Default}
          StrCpy $NotificationCode 27
          StrCpy $NotificationDetail "Windows could not run the setup notification helper. Check application control policy and Windows .NET Framework."
      ${EndSwitch}
      DetailPrint "Notification ${Mode} failed ($NotificationCode). $NotificationDetail"
      Goto ${Failure}
    ${EndIf}
  !macroend
!endif

Name "${Product} ${PACKAGE_VERSION}"
OutFile "${INSTALLER_OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\${InstallFolder}"
!ifndef APP_ICON
  !error "Supply the application icon."
!endif
Icon "${APP_ICON}"
UninstallIcon "${APP_ICON}"
BrandingText "Threadline"

Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

Var UpdateRestart
Var LockHandle
!ifdef REGISTER_ACTIVITY
Var NotificationDetail
Var NotificationCode
!endif
Var ResultCode
Var PriorBuild
Var PendingBuild
Var PriorVersion
Var PriorDisplayName
Var PriorLocation
Var PriorApp
Var PriorUninstaller
Var AppReplaced
Var UninstallerReplaced
Var PathToInspect
Var ParentPath
Var RollbackFailed

!macro MessageAndStop code explanation
  DetailPrint "${explanation}"
  MessageBox MB_OK|MB_ICONSTOP "${explanation}" /SD IDOK
  SetErrorLevel ${code}
  Quit
!macroend

!macro ReportRegistrationFailure
  !ifdef REGISTER_ACTIVITY
    ${If} $NotificationDetail != ""
      !insertmacro MessageAndStop $NotificationCode "$NotificationDetail"
    ${EndIf}
  !endif
!macroend

!macro LockInstaller
  System::Call 'kernel32::CreateMutexW(p 0, i 0, w "${MutexName}") p.r0 ?e'
  Pop $1
  StrCpy $LockHandle $0
  ${If} $0 == 0
  ${OrIf} $1 == 183
    !insertmacro MessageAndStop 13 "Another ${Product} setup operation is running. Wait for it to finish, then rerun this installer."
  ${EndIf}
!macroend

!macro RefuseReparse entry
  System::Call 'kernel32::GetFileAttributesW(w "${entry}") i.r0'
  ${If} $0 != -1
    IntOp $0 $0 & 0x400
    ${If} $0 != 0
      !insertmacro MessageAndStop 17 "The installation path contains a linked file or folder. Restore the ordinary per-user installation path and retry."
    ${EndIf}
  ${EndIf}
!macroend

!macro CheckAncestorPaths start
  StrCpy $PathToInspect "${start}"
  ${Do}
    ${If} $PathToInspect == ""
      ${ExitDo}
    ${EndIf}
    !insertmacro RefuseReparse "$PathToInspect"
    ${GetParent} "$PathToInspect" $ParentPath
    ${If} $ParentPath == $PathToInspect
      ${ExitDo}
    ${EndIf}
    StrCpy $PathToInspect $ParentPath
  ${Loop}
!macroend

!macro CheckPaths
  !insertmacro CheckAncestorPaths "$INSTDIR"
  !insertmacro CheckAncestorPaths "$SMPROGRAMS"
  !insertmacro RefuseReparse "$INSTDIR\threadline.exe"
  !insertmacro RefuseReparse "$INSTDIR\Uninstall.exe"
  !insertmacro RefuseReparse "$INSTDIR\${Stage}"
  !insertmacro RefuseReparse "$INSTDIR\${Stage}\owner.ini"
  !insertmacro RefuseReparse "$INSTDIR\${Stage}\candidate.exe"
  !insertmacro RefuseReparse "$INSTDIR\${Stage}\uninstaller.exe"
  !insertmacro RefuseReparse "$INSTDIR\${Stage}\previous.exe"
  !insertmacro RefuseReparse "$INSTDIR\${Stage}\previous-uninstaller.exe"
  !insertmacro RefuseReparse "$INSTDIR\${Stage}\removing.exe"
  !insertmacro RefuseReparse "$SMPROGRAMS\${Shortcut}"
  !ifdef LOCAL_FIXTURE & REGISTER_ACTIVITY
    !insertmacro RefuseReparse "$SMPROGRAMS\Threadline Preview"
    !insertmacro RefuseReparse "$SMPROGRAMS\Threadline Installer Test.lnk"
    !insertmacro RefuseReparse "$SMPROGRAMS\Threadline Preview.lnk"
  !endif
  ReadINIStr $1 "$INSTDIR\${Stage}\owner.ini" "Stage" "Identity"
  ${If} $1 != "${StageId}"
    IfFileExists "$INSTDIR\${Stage}\candidate.exe" foreign_stage 0
    IfFileExists "$INSTDIR\${Stage}\uninstaller.exe" foreign_stage 0
    IfFileExists "$INSTDIR\${Stage}\previous.exe" foreign_stage 0
    IfFileExists "$INSTDIR\${Stage}\previous-uninstaller.exe" foreign_stage 0
    IfFileExists "$INSTDIR\${Stage}\removing.exe" foreign_stage 0
    IfFileExists "$INSTDIR\${Stage}\owner.ini" foreign_stage owned_stage_checked
    foreign_stage:
    !insertmacro MessageAndStop 17 "The staging path contains files without a matching setup marker. Existing files were preserved."
    owned_stage_checked:
  ${EndIf}
!macroend

!macro RefuseRunningApp
  System::Call 'kernel32::SetEnvironmentVariableW(w "THREADLINE_SETUP_INSTANCE", w "$INSTDIR\threadline.exe") i.r0'
  ${If} $0 == 0
    !insertmacro MessageAndStop 18 "Could not prepare the application check. Rerun setup and check permission to install applications."
  ${EndIf}
  nsExec::ExecToStack /TIMEOUT=15000 '"$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe" -NoLogo -NoProfile -NonInteractive -Command "\
    $$ErrorActionPreference = $\'Stop$\'; $$env:PSModulePath = $$PSHOME + $\'\Modules$\'; \
    try { \
      foreach ($$process in (Microsoft.PowerShell.Management\Get-Process)) { \
        if ($$process.ProcessName -ieq $\'threadline$\' -and $$process.Path -ieq $$env:THREADLINE_SETUP_INSTANCE) { exit 42 } \
      } \
    } catch { exit 44 }; \
    exit 0"'
  Pop $ResultCode
  Pop $0
  ${If} $ResultCode == 42
    !insertmacro MessageAndStop 14 "${Product} is running. Quit it from the application and rerun."
  ${ElseIf} $ResultCode != 0
    DetailPrint "Running application check subprocess status: $ResultCode."
    !insertmacro MessageAndStop 18 "Could not check whether Threadline is running. Ensure Windows PowerShell is available, then rerun setup."
  ${EndIf}
!macroend

!macro RefuseLockedExecutable
  ${If} ${FileExists} "$INSTDIR\threadline.exe"
    # Request delete access so a process denying replacement is detected before staging.
    System::Call 'kernel32::CreateFileW(w "$INSTDIR\threadline.exe", i 65536, i 7, p 0, i 3, i 128, p 0) p.r0 ?e'
    Pop $1
    IntOp $2 $0 + 0
    ${If} $2 == -1
      ${If} $1 == 32
      ${OrIf} $1 == 33
        !insertmacro MessageAndStop 14 "Release the installed application's open file and rerun."
      ${EndIf}
      !insertmacro MessageAndStop 16 "Setup cannot replace the installed application's file. Check permissions and rerun."
    ${EndIf}
    System::Call 'kernel32::CloseHandle(p r0)'
  ${EndIf}
!macroend

!ifndef LOCAL_FIXTURE
  !macro VerifyPublisher candidate
    nsExec::ExecToStack /TIMEOUT=60000 '"$PLUGINSDIR\verify-publisher.exe" "${candidate}" "${PUBLISHER_PIN}"'
    Pop $ResultCode
    Pop $0
    ${If} $ResultCode != 0
      !insertmacro MessageAndStop 20 "Windows could not verify the approved publisher. Use a trusted, signed ${Product} package."
    ${EndIf}
  !macroend
!endif

!define THREADLINE_HANDOFF_TIMEOUT 30000
!include "update-handoff.nsh"

Function .onInit
  ${IfNot} ${IsNativeAMD64}
  ${OrIfNot} ${AtLeastWin11}
    !insertmacro MessageAndStop 11 "${Product} requires Windows 11 on x64 hardware."
  ${EndIf}
  !ifndef LOCAL_FIXTURE
    InitPluginsDir
    SetOutPath "$PLUGINSDIR"
    File /oname=verify-publisher.exe "${PUBLISHER_VERIFIER}"
    !insertmacro VerifyPublisher "$EXEPATH"
  !endif
  SetShellVarContext current
  SetRegView 64
  StrCpy $INSTDIR "$LOCALAPPDATA\Programs\${InstallFolder}"
  !insertmacro LockInstaller
  !insertmacro CheckPaths
  ReadRegStr $PriorLocation HKCU "${Registration}" "InstallLocation"
  ${If} $PriorLocation != ""
  ${AndIf} $PriorLocation != $INSTDIR
    !insertmacro MessageAndStop 17 "The registered location differs from the supported per-user path. The existing installation was preserved."
  ${EndIf}
  ${If} $PriorLocation == ""
    IfFileExists "$INSTDIR\threadline.exe" 0 no_unregistered_binary
      !insertmacro MessageAndStop 17 "An executable already exists in the installation folder without a matching record. Its files were preserved."
    no_unregistered_binary:
    IfFileExists "$INSTDIR\Uninstall.exe" 0 no_unregistered_uninstaller
      !insertmacro MessageAndStop 17 "An unregistered uninstaller already exists. Its files were preserved."
    no_unregistered_uninstaller:
    !ifdef LOCAL_FIXTURE & REGISTER_ACTIVITY
      IfFileExists "$SMPROGRAMS\Threadline Installer Test.lnk" unregistered_shortcut 0
      IfFileExists "$SMPROGRAMS\Threadline Preview.lnk" unregistered_shortcut 0
    !endif
    IfFileExists "$SMPROGRAMS\${Shortcut}" 0 no_unregistered_shortcut
    !ifdef LOCAL_FIXTURE & REGISTER_ACTIVITY
      unregistered_shortcut:
    !endif
      !insertmacro MessageAndStop 17 "A Start menu entry with this name already exists. Its files were preserved."
    no_unregistered_shortcut:
  ${EndIf}
  StrCpy $PriorBuild 0
  StrCpy $PendingBuild 0
  ReadRegDWORD $PriorBuild HKCU "${Registration}" "InstalledBuild"
  ReadRegDWORD $PendingBuild HKCU "${Registration}" "PendingBuild"
  ReadRegStr $PriorVersion HKCU "${Registration}" "DisplayVersion"
  ReadRegStr $PriorDisplayName HKCU "${Registration}" "DisplayName"
  ReadRegDWORD $0 HKCU "${History}" "HighestBuild"
  ${If} $0 != ""
  ${AndIf} ${PACKAGE_BUILD} < $0
    !insertmacro MessageAndStop 12 "This profile has been used with a newer package. Use the same or a newer installer to preserve compatibility."
  ${EndIf}
  ${If} $PriorBuild != ""
  ${AndIf} ${PACKAGE_BUILD} < $PriorBuild
    !insertmacro MessageAndStop 12 "An older installer cannot replace this version. Use the same or a newer installer."
  ${EndIf}
  ${If} $PendingBuild != ""
  ${AndIf} ${PACKAGE_BUILD} < $PendingBuild
    !insertmacro MessageAndStop 12 "A newer setup was interrupted. Use its installer again to recover the installation."
  ${EndIf}
  Call WaitForUpdateParent
  !insertmacro RefuseRunningApp
  !insertmacro RefuseLockedExecutable
FunctionEnd

Function VerifyCandidate
  System::Call 'kernel32::SetEnvironmentVariableW(w "THREADLINE_SETUP_PAYLOAD", w "$INSTDIR\${Stage}\candidate.exe") i.r0'
  ${If} $0 == 0
    !insertmacro MessageAndStop 18 "Could not prepare installation verification. Rerun setup."
  ${EndIf}
  nsExec::ExecToStack /TIMEOUT=60000 '"$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe" -NoLogo -NoProfile -NonInteractive -Command "\
    $$ErrorActionPreference = $\'Stop$\'; $$env:PSModulePath = $$PSHOME + $\'\Modules$\'; \
    try { \
      $$actual = (Microsoft.PowerShell.Utility\Get-FileHash -LiteralPath $$env:THREADLINE_SETUP_PAYLOAD -Algorithm SHA256).Hash; \
      if ($$actual -ine $\'${PAYLOAD_SHA256}$\') { exit 43 } \
    } catch { exit 44 }; \
    exit 0"'
  Pop $ResultCode
  Pop $0
  ${If} $ResultCode == 43
    Delete "$INSTDIR\${Stage}\candidate.exe"
    !insertmacro MessageAndStop 15 "The staged executable did not match the expected SHA-256 digest. Use an intact copy of this installer."
  ${ElseIf} $ResultCode != 0
    Delete "$INSTDIR\${Stage}\candidate.exe"
    DetailPrint "Staged executable verification subprocess status: $ResultCode."
    !insertmacro MessageAndStop 18 "Could not verify the staged executable. Check Windows PowerShell and local installation permissions."
  ${EndIf}
  !ifndef LOCAL_FIXTURE
    !insertmacro VerifyPublisher "$INSTDIR\${Stage}\candidate.exe"
  !endif
FunctionEnd

Section "Install Threadline" SEC_INSTALL
  SetOverwrite on
  StrCpy $PriorApp 0
  StrCpy $PriorUninstaller 0
  StrCpy $AppReplaced 0
  StrCpy $UninstallerReplaced 0
  ClearErrors
  SetOutPath "$INSTDIR\${Stage}"
  IfErrors stage_failure
  WriteINIStr "$INSTDIR\${Stage}\owner.ini" "Stage" "Identity" "${StageId}"
  IfErrors stage_failure
  !ifdef FIXTURE_FAIL_STAGING
    Goto stage_failure
  !endif
  File /oname=candidate.exe "${PAYLOAD_FILE}"
  IfErrors stage_failure
  Call VerifyCandidate
  ClearErrors
  WriteUninstaller "$INSTDIR\${Stage}\uninstaller.exe"
  IfErrors stage_failure

  IfFileExists "$INSTDIR\threadline.exe" 0 prepare_uninstaller
  System::Call 'kernel32::CopyFileW(w "$INSTDIR\threadline.exe", w "$INSTDIR\${Stage}\previous.exe", i 0) i.r0'
  StrCmp $0 0 stage_failure
  StrCpy $PriorApp 1
  prepare_uninstaller:
  IfFileExists "$INSTDIR\Uninstall.exe" 0 record_pending
  System::Call 'kernel32::CopyFileW(w "$INSTDIR\Uninstall.exe", w "$INSTDIR\${Stage}\previous-uninstaller.exe", i 0) i.r0'
  StrCmp $0 0 stage_failure
  StrCpy $PriorUninstaller 1

  record_pending:
  !ifdef REGISTER_ACTIVITY
    !insertmacro StageNotificationHelper
    !insertmacro NotificationRegistration Prepare stage_failure
  !endif
  ClearErrors
  WriteRegStr HKCU "${Registration}" "InstallLocation" "$INSTDIR"
  WriteRegDWORD HKCU "${Registration}" "PendingBuild" ${PACKAGE_BUILD}
  IfErrors commit_failure
  SetOutPath "$INSTDIR"
  !ifndef REGISTER_ACTIVITY
    CreateShortCut "$SMPROGRAMS\${Shortcut}" "$INSTDIR\threadline.exe"
    IfErrors commit_failure
  !endif
  System::Call 'kernel32::MoveFileExW(w "$INSTDIR\${Stage}\uninstaller.exe", w "$INSTDIR\Uninstall.exe", i 9) i.r0'
  StrCmp $0 0 commit_failure
  StrCpy $UninstallerReplaced 1
  System::Call 'kernel32::MoveFileExW(w "$INSTDIR\${Stage}\candidate.exe", w "$INSTDIR\threadline.exe", i 9) i.r0'
  StrCmp $0 0 busy_failure
  StrCpy $AppReplaced 1
  !ifdef REGISTER_ACTIVITY
    !insertmacro NotificationRegistration Apply commit_failure
  !endif
  ClearErrors
  WriteRegStr HKCU "${Registration}" "DisplayName" "${Product}"
  WriteRegStr HKCU "${Registration}" "DisplayVersion" "${PACKAGE_VERSION}"
  WriteRegStr HKCU "${Registration}" "DisplayIcon" "$INSTDIR\threadline.exe,0"
  WriteRegStr HKCU "${Registration}" "Publisher" "${PACKAGE_PUBLISHER}"
  WriteRegStr HKCU "${Registration}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${Registration}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${Registration}" "NoModify" 1
  WriteRegDWORD HKCU "${Registration}" "NoRepair" 1
  IfErrors commit_failure
  WriteRegDWORD HKCU "${Registration}" "InstalledBuild" ${PACKAGE_BUILD}
  IfErrors commit_failure
  WriteRegDWORD HKCU "${History}" "HighestBuild" ${PACKAGE_BUILD}
  IfErrors commit_failure
  DeleteRegValue HKCU "${Registration}" "PendingBuild"
  Delete "$INSTDIR\${Stage}\previous.exe"
  Delete "$INSTDIR\${Stage}\previous-uninstaller.exe"
  Delete "$INSTDIR\${Stage}\owner.ini"
  RMDir "$INSTDIR\${Stage}"
  # Ask the shell to reload icons so an existing taskbar or Start entry shows the current one.
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  DetailPrint "Installed ${Product} ${PACKAGE_VERSION} to $INSTDIR."
  Call FinishSuccessfulInstall
  SetErrorLevel 0
  Goto finished

  stage_failure:
  !insertmacro ReportRegistrationFailure
  !insertmacro MessageAndStop 16 "Setup could not stage the complete update. Free disk space or check permissions and rerun."

  busy_failure:
  Call Rollback
  !insertmacro MessageAndStop 14 "Setup could not replace the installed executable. Quit Threadline, release open files and rerun."

  commit_failure:
  Call Rollback
  !insertmacro ReportRegistrationFailure
  !insertmacro MessageAndStop 16 "Setup could not finish replacing files or registration. Check free space and permissions, then rerun the same installer."

  finished:
SectionEnd

Function Rollback
  !ifdef REGISTER_ACTIVITY
    !insertmacro NotificationRegistration Restore notification_rollback_failed
    Goto notification_rollback_done
    notification_rollback_failed:
      !insertmacro MessageAndStop 19 "Notification registration recovery requires rerunning this installer."
    notification_rollback_done:
  !endif
  StrCpy $RollbackFailed 0
  ${If} $AppReplaced == 1
    ${If} $PriorApp == 1
      System::Call 'kernel32::MoveFileExW(w "$INSTDIR\${Stage}\previous.exe", w "$INSTDIR\threadline.exe", i 9) i.r0'
      ${If} $0 == 0
        StrCpy $RollbackFailed 1
      ${EndIf}
    ${Else}
      ClearErrors
      Delete "$INSTDIR\threadline.exe"
      ${If} ${Errors}
        StrCpy $RollbackFailed 1
      ${EndIf}
    ${EndIf}
  ${EndIf}
  ${If} $UninstallerReplaced == 1
    ${If} $PriorUninstaller == 1
      System::Call 'kernel32::MoveFileExW(w "$INSTDIR\${Stage}\previous-uninstaller.exe", w "$INSTDIR\Uninstall.exe", i 9) i.r0'
      ${If} $0 == 0
        StrCpy $RollbackFailed 1
      ${EndIf}
    ${Else}
      ClearErrors
      Delete "$INSTDIR\Uninstall.exe"
      ${If} ${Errors}
        StrCpy $RollbackFailed 1
      ${EndIf}
    ${EndIf}
  ${EndIf}
  ${If} $RollbackFailed == 1
    !insertmacro MessageAndStop 19 "A file prevented rolling back the complete update. Setup kept its replacement files. Quit the application and rerun this exact installer to recover."
  ${EndIf}
  ClearErrors
  ${If} $PriorLocation == ""
    !ifndef REGISTER_ACTIVITY
    IfFileExists "$SMPROGRAMS\${Shortcut}" 0 +2
      Delete "$SMPROGRAMS\${Shortcut}"
    !endif
    DeleteRegKey HKCU "${Registration}"
  ${Else}
    WriteRegStr HKCU "${Registration}" "DisplayVersion" "$PriorVersion"
    ${If} $PriorDisplayName == ""
      DeleteRegValue HKCU "${Registration}" "DisplayName"
    ${Else}
      WriteRegStr HKCU "${Registration}" "DisplayName" "$PriorDisplayName"
    ${EndIf}
    ${If} $PriorBuild == ""
      DeleteRegValue HKCU "${Registration}" "InstalledBuild"
    ${Else}
      WriteRegDWORD HKCU "${Registration}" "InstalledBuild" $PriorBuild
    ${EndIf}
    ${If} $PendingBuild == ""
      DeleteRegValue HKCU "${Registration}" "PendingBuild"
    ${Else}
      WriteRegDWORD HKCU "${Registration}" "PendingBuild" $PendingBuild
    ${EndIf}
  ${EndIf}
  ${If} ${Errors}
    !insertmacro MessageAndStop 19 "Setup could not restore the previous registration. Rerun this exact installer to recover."
  ${EndIf}
FunctionEnd

Function un.onInit
  SetShellVarContext current
  SetRegView 64
  ReadRegStr $0 HKCU "${Registration}" "InstallLocation"
  ${If} $INSTDIR != "$LOCALAPPDATA\Programs\${InstallFolder}"
  ${OrIf} $0 != $INSTDIR
    !insertmacro MessageAndStop 17 "The uninstaller does not match the registered per-user installation. No files were removed."
  ${EndIf}
  !insertmacro LockInstaller
  !insertmacro CheckPaths
  !insertmacro RefuseRunningApp
  !insertmacro RefuseLockedExecutable
FunctionEnd

Section "Uninstall"
  !ifdef REGISTER_ACTIVITY
    !insertmacro StageNotificationHelper
    !insertmacro NotificationRegistration Prepare uninstall_failure
  !endif
  ClearErrors
  SetOutPath "$INSTDIR\${Stage}"
  WriteINIStr "$INSTDIR\${Stage}\owner.ini" "Stage" "Identity" "${StageId}"
  IfErrors uninstall_failure
  IfFileExists "$INSTDIR\threadline.exe" 0 remove_shortcut
  System::Call 'kernel32::MoveFileExW(w "$INSTDIR\threadline.exe", w "$INSTDIR\${Stage}\removing.exe", i 9) i.r0'
  StrCmp $0 0 uninstall_busy

  remove_shortcut:
  !ifdef REGISTER_ACTIVITY
    !insertmacro NotificationRegistration Remove uninstall_restore
  !else
  ClearErrors
  Delete "$SMPROGRAMS\${Shortcut}"
  IfErrors uninstall_restore
  !endif
  ClearErrors
  DeleteRegKey HKCU "${Registration}"
  IfErrors uninstall_restore
  Delete "$INSTDIR\${Stage}\candidate.exe"
  Delete "$INSTDIR\${Stage}\uninstaller.exe"
  Delete "$INSTDIR\${Stage}\previous.exe"
  Delete "$INSTDIR\${Stage}\previous-uninstaller.exe"
  Delete "$INSTDIR\${Stage}\removing.exe"
  Delete "$INSTDIR\${Stage}\owner.ini"
  Delete "$INSTDIR\Uninstall.exe"
  SetOutPath "$LOCALAPPDATA\Programs"
  RMDir "$INSTDIR\${Stage}"
  RMDir "$INSTDIR"
  DetailPrint "Removed the application and Start menu entry. Local profile data and credentials are retained."
  SetErrorLevel 0
  Goto uninstall_finished

  uninstall_restore:
  IfFileExists "$INSTDIR\${Stage}\removing.exe" 0 uninstall_failure
  System::Call 'kernel32::MoveFileExW(w "$INSTDIR\${Stage}\removing.exe", w "$INSTDIR\threadline.exe", i 9) i.r0'
  StrCmp $0 0 uninstall_restoration_failure
  !ifdef REGISTER_ACTIVITY
    !insertmacro NotificationRegistration Restore uninstall_restoration_failure
  !else
    CreateShortCut "$SMPROGRAMS\${Shortcut}" "$INSTDIR\threadline.exe"
  !endif
  uninstall_failure:
  !insertmacro ReportRegistrationFailure
  !insertmacro MessageAndStop 16 "The application files or Start menu entry could not be updated. Check the per-user installation permissions and retry uninstalling."

  uninstall_busy:
  !insertmacro MessageAndStop 14 "Quit Threadline and release open application files before uninstalling."

  uninstall_restoration_failure:
  !insertmacro MessageAndStop 19 "A file prevented restoring the executable. The uninstaller kept the application file in its staging folder. Quit the application and run the same setup to repair it."

  uninstall_finished:
SectionEnd
