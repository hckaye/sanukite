import SwiftUI

/// The conversation, below the text of a wide window or on the sheet of a narrow one.
struct Assistant: View {
    @ObservedObject var desk: Desk
    @ObservedObject var panel: AssistantPanel
    /// A sheet has a button of its own that closes it.
    var onSheet = false
    @State private var confirming = false
    /// The keyboard is in the message. Elsewhere, the key of Send ticks the task in the note.
    @FocusState private var writes: Bool
    @Environment(\.dynamicTypeSize) private var textSize
    /// One below the other, where a line has no room for all.
    private var stacked: Bool { onSheet || textSize.isAccessibilitySize }

    private var connectionSheet: Binding<Bool> {
        Binding(get: { panel.loaded && panel.editingAPI }, set: { panel.editingAPI = $0 })
    }
    private var service: Binding<AIService> {
        Binding(get: { panel.preferences.service }, set: { panel.choose($0) })
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if panel.hasNobody && panel.turns.isEmpty { invitation } else {
                header
                modelControls
                conversation
                if !panel.error.isEmpty {
                    Text(verbatim: panel.error).foregroundStyle(.danger).lineLimit(3).help(panel.error).textSelection(.enabled)
                }
                if panel.explains, let needs = panel.needs { explanation(needs) }
                composer
            }
        }
        .padding(14).frame(minHeight: 160, idealHeight: 300)
        .task(id: desk.core.root) { await panel.appear(in: desk.core) }
        .task(id: panel.loaded ? [panel.preferences.service.rawValue, panel.preferences.modelID] : []) { await panel.lookUp() }
        .sheet(isPresented: connectionSheet) {
            APISettings(endpoint: panel.preferences.endpoint, key: panel.apiKey, saves: panel.preferences.savesKey,
                        busy: panel.working) { endpoint, key, saves in
                panel.connect(endpoint, key: key, saving: saves)
            }
        }
    }

    /// What the panel does, and the one way to begin.
    private var invitation: some View {
        VStack(spacing: 14) {
            if !onSheet {
                HStack {
                    Spacer()
                    Button { panel.isOpen = false } label: { Text(tr("Close")).frame(minHeight: Look.target) }
                }
            }
            Spacer(minLength: 0)
            Text(AssistantPanel.purpose).foregroundStyle(.muted).multilineTextAlignment(.center).frame(maxWidth: 460)
            MainButton(tr("AI Settings")) { panel.editingAPI = true }
            Spacer(minLength: 0)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
    /// The same beside the message that could not go.
    private func explanation(_ needs: String) -> some View {
        let layout = stacked ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4)) : AnyLayout(HStackLayout(spacing: 12))
        return layout {
            Text(needs).foregroundStyle(.muted).fixedSize(horizontal: false, vertical: true)
            if panel.needsSettings {
                Button { panel.editingAPI = true } label: { Text(tr("AI Settings")).frame(minHeight: Look.target) }
            }
        }
    }

    private var header: some View {
        HStack {
            if AIService.offered.count > 1 { tools }
            if panel.usesAPI {
                Button { panel.editingAPI = true } label: {
                    Label(panel.preferences.endpoint.components?.host ?? tr("API Settings"), systemImage: "slider.horizontal.3")
                        .lineLimit(1).truncationMode(.middle)
                        .frame(minHeight: Look.target).contentShape(Rectangle())
                }
                .disabled(panel.working)
                .accessibilityLabel(tr("API Settings"))
                .help(panel.preferences.endpoint.address.isEmpty ? tr("API Settings") : panel.preferences.endpoint.address)
            } else {
                Text(verbatim: desk.core.name).foregroundStyle(.muted).lineLimit(1)
            }
            Spacer(minLength: 0)
            Button { panel.resetChat() } label: {
                Label(tr("New Chat"), systemImage: "square.and.pencil")
                    .frame(minWidth: Look.target, minHeight: Look.target).contentShape(Rectangle())
            }
            .labelStyle(.iconOnly).help(tr("New Chat")).disabled(panel.working)
            if !onSheet {
                Button { panel.isOpen = false } label: { Text(tr("Close")).frame(minHeight: Look.target) }
            }
        }
    }
    private var tools: some View {
        Picker(tr("AI Tool"), selection: service) {
            ForEach(AIService.offered, id: \.self) { tool in
                let missing = tool != .openai && panel.available[tool.rawValue] == false
                Text(missing ? tr("{0} (not installed)", tool.title) : tool.title).tag(tool)
            }
        }
        .labelsHidden().frame(width: 165).disabled(panel.working)
    }

    private var modelControls: some View {
        Group {
            if stacked {
                VStack(alignment: .leading, spacing: 4) {
                    model
                    HStack(spacing: 8) { effort; fetching }
                }
            } else {
                HStack(spacing: 8) {
                    model.frame(minWidth: 90, maxWidth: .infinity)
                    effort.frame(minWidth: 90, idealWidth: 145, maxWidth: 170)
                    fetching
                }
            }
        }
        .disabled(panel.working)
    }
    private var model: some View {
        AssistantChoice(title: tr("Model"), prompt: panel.usesAPI ? tr("Model ID") : tr("Default Model"),
                        choices: panel.remoteModels.isEmpty ? (panel.options?.models ?? []) : panel.remoteModels,
                        allowsDefault: !panel.usesAPI, value: $panel.preferences.model)
    }
    @ViewBuilder private var effort: some View {
        if panel.preferences.service != .gemini && panel.options?.efforts.isEmpty != true {
            AssistantChoice(title: tr("Reasoning Effort"), prompt: tr("Effort (Default)"),
                            choices: panel.options?.efforts ?? [], value: $panel.preferences.effort)
        }
    }
    @ViewBuilder private var fetching: some View {
        if panel.usesAPI {
            if panel.fetching {
                ProgressView().controlSize(.small)
                Button(tr("Cancel")) { panel.cancelFetch() }
            } else {
                Button { panel.fetchModels() } label: {
                    ViewThatFits(in: .horizontal) {
                        Text(tr("Fetch Models"))
                        Image(systemName: "arrow.down.circle")
                    }
                    .frame(minWidth: Look.target, minHeight: Look.target).contentShape(Rectangle())
                }
                .accessibilityLabel(tr("Fetch Models")).help(tr("Fetch Models"))
                .disabled(panel.preferences.endpoint.components == nil)
            }
        }
    }

    private var conversation: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 10) {
                    ForEach(panel.turns) { turn in
                        Text(verbatim: turn.question).font(.body.weight(.semibold)).textSelection(.enabled)
                        Text(verbatim: turn.response.isEmpty ? tr("Waiting…") : turn.response)
                            .foregroundStyle(turn.failed ? Color.danger : Color.primary)
                            .textSelection(.enabled)
                    }
                    if let finished = panel.finished { offers(finished) }
                    Color.clear.frame(height: 1).id("bottom")
                }.frame(maxWidth: .infinity, alignment: .leading)
            }
            .onChange(of: panel.turns.last?.response) { _, _ in proxy.scrollTo("bottom") }
            .onChange(of: panel.finished) { _, _ in proxy.scrollTo("bottom") }
            // A conversation that comes back shows its end.
            .onAppear { if !panel.turns.isEmpty { proxy.scrollTo("bottom") } }
        }
    }
    private func offers(_ finished: String) -> some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 16) { offerButtons(finished) }
            VStack(alignment: .leading, spacing: 4) { offerButtons(finished) }
        }
    }
    @ViewBuilder private func offerButtons(_ finished: String) -> some View {
        Button { desk.suggest(finished) } label: { Text(tr("Compare with Selection")).frame(minHeight: Look.target) }
        if panel.offered > 0 {
            Button { desk.offerFiles(finished) } label: { Text(tr("Review Files ({0})", panel.offered)).frame(minHeight: Look.target) }
                .help(tr("Review file changes before saving."))
        }
    }

    private var composer: some View {
        Group {
            if stacked {
                VStack(alignment: .leading, spacing: 4) {
                    message
                    HStack { create; Spacer(minLength: 8); send }
                }
            } else {
                HStack { message; create; send }
            }
        }
        .confirmationDialog(tr("Send to {0}?", panel.usesAPI ? panel.preferences.endpoint.address : panel.preferences.service.title),
                            isPresented: $confirming, titleVisibility: .visible) {
            Button(tr("Send")) { panel.confirmed = true; panel.send() }
            Button(tr("Cancel"), role: .cancel) {}
        } message: {
            if panel.usesAPI {
                Text(tr("The API receives your message and this chat’s history."))
            } else {
                Text(tr("Your message and notes may be sent to the provider. Direct edits by the tool bypass review."))
            }
        }
    }
    private var message: some View {
        TextField("", text: $panel.draft, prompt: Text(tr("Message")), axis: .vertical)
            .accessibilityLabel(tr("Message"))
            .lineLimit(1...5).textFieldStyle(.roundedBorder).focused($writes)
    }
    private var create: some View {
        Toggle(tr("Create App"), isOn: $panel.appRequest).toggleStyle(.button).disabled(panel.working)
            .help(tr("Review proposed HTML files before saving."))
            .frame(minHeight: Look.target)
    }
    @ViewBuilder private var send: some View {
        if panel.working {
            Button { panel.stop() } label: { Text(tr("Stop")).frame(minWidth: Look.target, minHeight: Look.target) }
        } else {
            Button {
                if panel.needs != nil { panel.explain() } else if panel.confirmed { panel.send() } else { confirming = true }
            } label: { Text(tr("Send")).frame(minWidth: Look.target, minHeight: Look.target) }
            .keyboardShortcut(writes ? KeyboardShortcut(.return, modifiers: .command) : nil)
            .disabled(panel.needs == nil && !panel.canSend)
        }
    }
}
