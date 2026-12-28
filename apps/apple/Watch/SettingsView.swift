import LumennaApp
import SwiftUI

/// The settings that sync, in the form the iPhone and the Mac show them
/// (`Shared/Forms/Settings.swift`), and About, the core's lines. Backups and exports are the
/// phone's: a watch has nowhere to save a file or pick one, which it tells the app as it starts
/// (`Abilities`).
struct SettingsView: View {
    @EnvironmentObject private var core: Core

    var body: some View {
        Hosted(core: core).navigationTitle(Commands.title("settings"))
    }

    private struct Hosted: View {
        @StateObject private var model: SettingsModel
        private let core: Core

        init(core: Core) {
            self.core = core
            _model = StateObject(wrappedValue: SettingsModel(core: core))
        }

        var body: some View {
            List {
                // The core's pages, only those with something on them here, in its order: Devices
                // the watch's own list of them, About its lines, and a page with no setting and no
                // lines left out, since what it holds are buttons for files, which are the phone's.
                ForEach(model.pages.filter { $0.id == "devices" || !$0.keys.isEmpty || !$0.lines.isEmpty }, id: \.id) { page in
                    if page.id == "devices" {
                        NavigationLink(page.title) { DevicesView() }
                    } else {
                        NavigationLink(page.title) { SettingsPageForm(model: model, id: page.id).navigationTitle(page.title) }
                    }
                }
                // What is done to the store as a whole, the watch's own whole like every device's.
                StoreActions(model: model)
            }
        }
    }
}

/// The paired devices, as the phone lists them: the app's Devices page, from the synced list.
/// The watch is not one of them and syncs with none directly, so each says only its platform
/// and version, and the page says the watch syncs through its phone. Each offers its actions,
/// the app's, when tapped; pairing a new one is the phone's.
struct DevicesView: View {
    @EnvironmentObject private var core: Core
    @EnvironmentObject private var asker: WatchAsker

    var body: some View {
        _ = core.generation
        let page = core.app.view.devices
        let lines = core.app.lines.devices
        let devices = page?.list?.devices ?? []
        return List {
            // How this watch syncs, the app's: through its phone.
            if let status = page?.status, !status.isEmpty {
                Text(status).font(.footnote)
            }
            if let list = page?.list, list.devices.isEmpty {
                Text(list.empty)
            }
            ForEach(Array(devices.enumerated()), id: \.element.nodeId) { index, device in
                let line = index < lines.count ? lines[index] : nil
                let title = line?.title ?? device.name
                let detail = line?.detail ?? ""
                Button {
                    asker.offer(title, device.offered, on: device.nodeId, side: .devices)
                } label: {
                    VStack(alignment: .leading) {
                        Text(title)
                        Text(detail).font(.footnote).foregroundStyle(Color.quietLabel)
                    }
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(title)
                    .accessibilityValue(detail)
                }
            }
        }
        .navigationTitle(Wording.devices)
        .onAppear { core.app.send(.devices(.show)) }
    }
}
