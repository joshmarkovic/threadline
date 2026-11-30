// Per-user notification integration for Threadline's two fixed installer channels.
using System;
using System.IO;
using System.Security;
using System.Runtime.InteropServices;
using Microsoft.Win32;

internal sealed class NotificationRegistration
{
    private const string Display = "Threadline";
    private const string OriginalDisplay = "Threadline Installer Test";
    private const string PreviewDisplay = "Threadline Preview";
    private readonly bool local;
    private readonly string identity, app, linkFolder;
    private readonly string[] links;
    private readonly string serverKey, senderKey, classKey, classText, scratch;
    private readonly Guid activator;
    private const string SnapshotFormat = "Threadline notification registration 2";
    private const string SnapshotName = "threadline-notification.snapshot";
    private const string NextLink = "threadline-notification.new.lnk";

    private NotificationRegistration(bool local)
    {
        this.local = local;
        string folder = local ? OriginalDisplay : Display;
        identity = local ? "Threadline.InstallTest" : "Threadline.Desktop";
        activator = new Guid(local ? "df3bb9a2-0794-44a6-b130-a35197093afe" : "5a20cea8-a5d8-4b5e-9be3-4121ba0aa753");
        classText = activator.ToString("B");
        string classes = @"Software\Classes\";
        string data = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        string programs = Environment.GetFolderPath(Environment.SpecialFolder.Programs);
#if THREADLINE_HELPER_TEST
        // The migration test points the helper at scratch folders and a scratch registry key.
        data = Environment.GetEnvironmentVariable("THREADLINE_HELPER_TEST_DATA");
        programs = Environment.GetEnvironmentVariable("THREADLINE_HELPER_TEST_PROGRAMS");
        classes = Environment.GetEnvironmentVariable("THREADLINE_HELPER_TEST_KEY") + @"\";
        if (data == null || programs == null || classes.Length < 2) throw new IOException("The helper test locations are missing.");
#endif
        classKey = classes + @"CLSID\" + classText;
        serverKey = classKey + @"\LocalServer32";
        senderKey = classes + @"AppUserModelId\" + identity;
        if (!Path.IsPathRooted(data) || !Directory.Exists(programs))
            throw new IOException("The current user's application or Start menu directory is unavailable.");
        app = Path.Combine(data, "Programs", folder, "threadline.exe");
        // Stable and preview use separate Start paths with the same display name.
        linkFolder = local ? Path.Combine(programs, PreviewDisplay) : programs;
        string current = Path.Combine(linkFolder, Display + ".lnk");
        links = local ? new[] { current, Path.Combine(programs, OriginalDisplay + ".lnk"), Path.Combine(programs, PreviewDisplay + ".lnk") } : new[] { current };
        scratch = AppDomain.CurrentDomain.BaseDirectory;
    }

    private string Command { get { return "\"" + app + "\" --notification-com-server"; } }

    [STAThread]
    private static int Main(string[] args)
    {
        if (!Environment.Is64BitProcess || args.Length != 2 || (args[1] != "Local" && args[1] != "Release"))
            return 20;
        try
        {
            var registration = new NotificationRegistration(args[1] == "Local");
            switch (args[0])
            {
                case "Prepare": registration.Prepare(); break;
                case "Apply": registration.Apply(); break;
                case "Restore": registration.Restore(); break;
                case "Remove": registration.Remove(); break;
                default: return 20;
            }
            Console.WriteLine("Completed " + args[0] + " for the current user's Threadline notification registration.");
            return 0;
        }
        catch (InvalidDataException)
        { Console.Error.WriteLine("The staged notification snapshot or shortcut did not verify. Rerun the matching installer."); return 21; }
        catch (InvalidOperationException)
        { Console.Error.WriteLine("The existing Start menu shortcut or notification registration belongs to another target."); return 22; }
        catch (UnauthorizedAccessException)
        { Console.Error.WriteLine("Windows denied access to the current user's Start menu, registry or setup staging directory."); return 23; }
        catch (SecurityException)
        { Console.Error.WriteLine("Windows policy denied the notification registration operation."); return 24; }
        catch (COMException error)
        { Console.Error.WriteLine("Windows Shell could not verify or save the Threadline shortcut (HRESULT 0x{0:X8}).", error.ErrorCode); return 25; }
        catch (IOException error)
        { Console.Error.WriteLine("The staged notification file could not be read or written (HRESULT 0x{0:X8}).", error.HResult); return 26; }
        catch (SystemException error)
        { Console.Error.WriteLine("The Windows registration helper failed (HRESULT 0x{0:X8}).", error.HResult); return 27; }
    }
    private bool Accepts(string value, string expected, bool senderName)
    {
        return String.Equals(value, expected, StringComparison.OrdinalIgnoreCase) ||
            (local && senderName && (String.Equals(value, OriginalDisplay, StringComparison.OrdinalIgnoreCase) ||
                String.Equals(value, PreviewDisplay, StringComparison.OrdinalIgnoreCase)));
    }
    private string Read(string keyName, string name, string expected, bool senderName = false)
    {
        using (RegistryKey key = Registry.CurrentUser.OpenSubKey(keyName))
        {
            if (key == null) return null;
            object raw = key.GetValue(name, null, RegistryValueOptions.DoNotExpandEnvironmentNames);
            if (raw == null) return null;
            string value = raw as string;
            if (value == null || key.GetValueKind(name) != RegistryValueKind.String || !Accepts(value, expected, senderName))
                throw new InvalidOperationException();
            return value;
        }
    }
    private string[] Values()
    {
        return new[]
        {
            Read(serverKey, "", Command), Read(senderKey, "CustomActivator", classText),
            Read(senderKey, "DisplayName", Display, true)
        };
    }
    private static void Write(string keyName, string name, string value)
    {
        if (value != null)
        {
            using (RegistryKey k = Registry.CurrentUser.CreateSubKey(keyName)) k.SetValue(name, value, RegistryValueKind.String);
        }
        else
        {
            using (RegistryKey k = Registry.CurrentUser.OpenSubKey(keyName, true)) if (k != null) k.DeleteValue(name, false);
        }
    }
    private static void RemoveEmpty(string name)
    {
        using (RegistryKey key = Registry.CurrentUser.OpenSubKey(name))
            if (key == null || key.SubKeyCount != 0 || key.ValueCount != 0) return;
        Registry.CurrentUser.DeleteSubKey(name, false);
    }
    private void SetValues(string[] values)
    {
        Write(serverKey, "", values[0]);
        Write(senderKey, "CustomActivator", values[1]);
        Write(senderKey, "DisplayName", values[2]);
        RemoveEmpty(serverKey); RemoveEmpty(classKey); RemoveEmpty(senderKey);
    }
    private void CheckLinks()
    {
        if (Directory.Exists(linkFolder) && (File.GetAttributes(linkFolder) & FileAttributes.ReparsePoint) != 0)
            throw new InvalidOperationException();
        for (int i = 0; i < links.Length; i++)
        {
            string path = links[i];
            if (File.Exists(path) && ((File.GetAttributes(path) & FileAttributes.ReparsePoint) != 0 ||
                !ThreadlineToastShortcut.TargetsExecutable(path, app) ||
                !ThreadlineToastShortcut.CompatibleAppId(path, identity, i > 0 || !local))) throw new InvalidOperationException();
        }
    }
    private string At(string name) { return Path.Combine(scratch, name); }
    private string Backup(int index) { return At("threadline-notification.previous-" + index + ".lnk"); }
    private void Prepare()
    {
        CheckLinks();
        string[] values = Values();
        using (var file = new FileStream(At(SnapshotName), FileMode.CreateNew, FileAccess.Write, FileShare.None))
        using (var writer = new BinaryWriter(file))
        {
            writer.Write(SnapshotFormat); writer.Write(identity);
            writer.Write(Directory.Exists(linkFolder));
            for (int i = 0; i < links.Length; i++)
            {
                bool present = File.Exists(links[i]);
                if (present) File.Copy(links[i], Backup(i), false);
                writer.Write(present);
            }
            foreach (string value in values) { writer.Write(value != null); if (value != null) writer.Write(value); }
            file.Flush(true);
        }
    }
    private string[] Snapshot(out bool[] present, out bool hadFolder)
    {
        string[] expected = { Command, classText, Display };
        var file = new FileInfo(At(SnapshotName));
        if (!file.Exists || file.Length > 131072 || (file.Attributes & FileAttributes.ReparsePoint) != 0) throw new InvalidDataException();
        using (var reader = new BinaryReader(file.OpenRead()))
        {
            if (reader.ReadString() != SnapshotFormat || reader.ReadString() != identity) throw new InvalidDataException();
            hadFolder = reader.ReadBoolean();
            present = new bool[links.Length];
            for (int i = 0; i < present.Length; i++) present[i] = reader.ReadBoolean();
            string[] values = new string[3];
            for (int i = 0; i < values.Length; i++)
                if (reader.ReadBoolean())
                {
                    values[i] = reader.ReadString();
                    if (!Accepts(values[i], expected[i], i == 2)) throw new InvalidDataException();
                }
            if (reader.BaseStream.Position != reader.BaseStream.Length) throw new InvalidDataException();
            return values;
        }
    }
    private void RemoveLink(string path)
    {
        if (!File.Exists(path)) return;
        File.Delete(path);
        ThreadlineToastShortcut.NotifyRemovedLink(path);
    }
    private void RemoveEmptyLinkFolder()
    {
        if (local && Directory.Exists(linkFolder) && Directory.GetFileSystemEntries(linkFolder).Length == 0)
            Directory.Delete(linkFolder);
    }
    private void Apply()
    {
        bool[] present;
        bool hadFolder;
        Snapshot(out present, out hadFolder); CheckLinks(); Values();
        if (!File.Exists(app)) throw new IOException("The staged replacement executable is unavailable.");
        string staged = At(NextLink);
        ThreadlineToastShortcut.CreateOwnedLinkWithActivator(staged, app, identity, activator);
        if (!ThreadlineToastShortcut.LinkMatches(staged, identity, app) || !ThreadlineToastShortcut.LinkHasActivator(staged, activator)) throw new InvalidDataException();
        Directory.CreateDirectory(linkFolder);
        File.Copy(staged, links[0], present[0]);
        SetValues(new[] { Command, classText, Display });
        ThreadlineToastShortcut.NotifyPublishedLink(links[0], present[0]);
        for (int i = 1; i < links.Length; i++) RemoveLink(links[i]);
    }
    private void Restore()
    {
        if (!File.Exists(At(SnapshotName))) return;
        bool[] present;
        bool hadFolder;
        string[] values = Snapshot(out present, out hadFolder);
        CheckLinks(); Values();
        if (hadFolder) Directory.CreateDirectory(linkFolder);
        for (int i = 0; i < links.Length; i++)
        {
            if (present[i])
            {
                if (!ThreadlineToastShortcut.TargetsExecutable(Backup(i), app) ||
                    !ThreadlineToastShortcut.CompatibleAppId(Backup(i), identity, i > 0 || !local)) throw new InvalidDataException();
                bool exists = File.Exists(links[i]);
                File.Copy(Backup(i), links[i], exists);
                ThreadlineToastShortcut.NotifyPublishedLink(links[i], exists);
            }
            else RemoveLink(links[i]);
        }
        if (!hadFolder) RemoveEmptyLinkFolder();
        SetValues(values);
    }
    private void Remove()
    {
        bool[] present;
        bool hadFolder;
        Snapshot(out present, out hadFolder); CheckLinks(); Values();
        SetValues(new string[3]);
        foreach (string path in links) RemoveLink(path);
        if (present[0]) RemoveEmptyLinkFolder();
    }
}
