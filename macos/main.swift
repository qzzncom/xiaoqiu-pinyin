import AppKit
import InputMethodKit

let xiaoqiuDataDirectory = FileManager.default.homeDirectoryForCurrentUser
    .appendingPathComponent("Library/Application Support/Xiaoqiu", isDirectory: true)

@MainActor
func openLexiconManager() {
    openSettingsHelper("小秋词库管理.app")
}

@MainActor
func openWritingSettings() {
    openSettingsHelper("小秋写作训练.app")
}

// A separate process can accept Chinese text from the IME while exploring
// writing models. File pickers and training never run on the IMK thread.
@MainActor
private func openSettingsHelper(_ name: String) {
    let app = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers").appendingPathComponent(name)
    NSWorkspace.shared.openApplication(at: app, configuration: .init()) { _, error in
        if let error {
            DispatchQueue.main.async { NSAlert(error: error).runModal() }
        }
    }
}

let bundle = Bundle.main
guard let connection = bundle.object(forInfoDictionaryKey: "InputMethodConnectionName") as? String,
      let identifier = bundle.bundleIdentifier, let resources = bundle.resourceURL,
      let controller = bundle.object(forInfoDictionaryKey: "InputMethodServerControllerClass") as? String,
      NSClassFromString(controller) == XiaoqiuInputController.self else {
    NSLog("小秋拼音输入法的输入法组件未能加载，请检查应用包。")
    exit(1)
}
if CommandLine.arguments.contains("--check-host") {
    print("bundle=\(identifier) connection=\(connection) controller=\(controller)")
    exit(0)
}

let application = NSApplication.shared
application.setActivationPolicy(.accessory)
guard let server = IMKServer(name: connection, bundleIdentifier: identifier) else {
    NSLog("小秋拼音输入法无法启动输入法服务。")
    exit(1)
}
do {
    try FileManager.default.createDirectory(at: xiaoqiuDataDirectory, withIntermediateDirectories: true,
                                            attributes: [.posixPermissions: 0o700])
} catch {
    NSLog("小秋拼音输入法无法创建用户数据目录。")
}
xq_init(resources.path, xiaoqiuDataDirectory.path)
withExtendedLifetime(server) { application.run() }
