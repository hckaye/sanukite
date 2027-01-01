import SwiftUI

struct NoteProperty: Decodable {
    let name, kind, value: String
    let editable: Bool
    /// A list has an item on each line, and is shown as it stands in a note.
    var shown: String {
        kind == "list" ? value.split(whereSeparator: \.isNewline).joined(separator: ", ") : value
    }
}

struct PropertySnapshot {
    let text: String
    private let generation: Int
    private let session: UUID

    @MainActor init(_ desk: Desk) {
        desk.editor?.capture()
        text = desk.source
        generation = desk.document
        session = desk.panelSession
    }

    @MainActor func apply(to desk: Desk, name: String, kind: String, value: String,
                          originalName: String?, remove: Bool = false) async throws {
        @MainActor func check() throws {
            desk.editor?.capture()
            guard desk.panel == .properties, desk.ready, !desk.busy, desk.panelSession == session,
                  generation == desk.document, !desk.composing, !desk.needsSnapshot,
                  text.utf8.elementsEqual(desk.source.utf8) else {
                throw Failure(tr("The note changed. Reopen the property."))
            }
        }
        try check()
        var fields: [String: Any] = ["text": text, "name": name, "kind": kind, "value": value]
        if let originalName { fields["originalName"] = originalName }
        if remove { fields["remove"] = true }
        let selected = desk.selection
        let result = try await desk.core.get(TextResult.self, "setProperty", fields)
        let edit = await Task.detached {
            NoteEdit.propertyChange(from: text, to: result.text, selection: selected)
        }.value
        try Task.checkCancellation()
        try check()
        guard desk.mode != .read else {
            // The reading view takes no typing. The text below it takes the lines as one step.
            guard let change = TextMove(from: text, to: result.text) else { return }
            guard desk.sourceEditor?.take(change) == true else { throw Failure(tr("The note changed. Reopen the property.")) }
            return
        }
        if let edit {
            guard desk.selection == selected, desk.editor?.replace(edit) == true else {
                throw Failure(tr("The note changed. Reopen the property."))
            }
        }
    }
}

private struct PropertyDraft: Identifiable {
    let id = UUID()
    let snapshot: PropertySnapshot
    let original: NoteProperty?
}

struct PropertyListView: View {
    @ObservedObject var desk: Desk
    @State private var snapshot: PropertySnapshot?
    @State private var fields: [NoteProperty] = []
    @State private var draft: PropertyDraft?
    @State private var updates = 0

    var body: some View {
        Form {
            if let snapshot {
                ForEach(fields.indices, id: \.self) { index in
                    let item = fields[index]
                    if item.editable {
                        Button { draft = PropertyDraft(snapshot: snapshot, original: item) } label: {
                            row(item)
                        }.buttonStyle(.plain)
                    } else {
                        row(item).textSelection(.enabled)
                    }
                }
                Button { draft = PropertyDraft(snapshot: snapshot, original: nil) } label: {
                    Label(tr("Add Property"), systemImage: "plus")
                }
            } else if desk.problem.isEmpty { ProgressView() }
        }
        .formStyle(.grouped)
        .task(id: [desk.document, updates]) {
            snapshot = nil
            let original = PropertySnapshot(desk)
            do {
                let result = try await desk.core.get([NoteProperty].self, "properties", ["text": original.text])
                try Task.checkCancellation()
                fields = result
                snapshot = original
            } catch { if !Task.isCancelled { desk.problem = error.localizedDescription } }
        }
        .sheet(item: $draft, onDismiss: { updates += 1 }) { item in
            PropertyEditor(desk: desk, draft: item)
        }
    }

    private func row(_ item: NoteProperty) -> some View {
        HStack {
            Text(verbatim: item.name).fontWeight(.medium)
            Spacer()
            if item.kind == "checkbox" {
                Image(systemName: item.value == "true" ? "checkmark.square" : "square")
                    .accessibilityLabel(item.value == "true" ? tr("Checked") : tr("Unchecked"))
            } else {
                Text(verbatim: item.shown).foregroundStyle(.muted).lineLimit(3).multilineTextAlignment(.trailing)
            }
            if !item.editable {
                Image(systemName: "lock").foregroundStyle(.muted)
                    .accessibilityLabel(tr("Read Only")).help(tr("Read Only"))
            } else {
                Image(systemName: "chevron.right").font(.caption).foregroundStyle(.muted)
            }
        }.contentShape(Rectangle())
    }
}

private enum PropertyKind: String, CaseIterable {
    case text, list, number, checkbox, date, datetime
    var title: String {
        switch self {
        case .text: return tr("Text")
        case .list: return tr("List")
        case .number: return tr("Number")
        case .checkbox: return tr("Checkbox")
        case .date: return tr("Date")
        case .datetime: return tr("Date and Time")
        }
    }
    func formatter(seconds: Bool = false) -> DateFormatter {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.calendar = Calendar(identifier: .gregorian)
        formatter.dateFormat = self == .date ? "yyyy-MM-dd" : seconds ? "yyyy-MM-dd'T'HH:mm:ss" : "yyyy-MM-dd'T'HH:mm"
        return formatter
    }
}

private struct PropertyEditor: View {
    @ObservedObject var desk: Desk
    let draft: PropertyDraft
    @Environment(\.dismiss) private var dismiss
    @State private var name: String
    @State private var kind: PropertyKind
    @State private var value: String
    @State private var saving = false
    @State private var deleting = false
    @State private var problem = ""

    init(desk: Desk, draft: PropertyDraft) {
        self.desk = desk
        self.draft = draft
        _name = State(initialValue: draft.original?.name ?? "")
        _kind = State(initialValue: PropertyKind(rawValue: draft.original?.kind ?? "") ?? .text)
        _value = State(initialValue: draft.original?.value ?? "")
    }

    var body: some View {
        NavigationStack {
            Form {
                TextField(tr("Name"), text: $name).autocorrectionDisabled()
                Picker(tr("Type"), selection: $kind) {
                    ForEach(PropertyKind.allCases, id: \.self) { Text($0.title).tag($0) }
                }
                .onChange(of: kind) { old, new in
                    if new == .checkbox { value = value == "true" ? "true" : "false" }
                    if new == .date || new == .datetime {
                        let date = old.formatter(seconds: value.count == 19).date(from: value) ?? Date()
                        value = new.formatter().string(from: date)
                    }
                }
                switch kind {
                case .checkbox:
                    Toggle(tr("Value"), isOn: Binding(get: { value == "true" }, set: { value = $0 ? "true" : "false" }))
                case .date, .datetime:
                    let formatter = kind.formatter(seconds: value.count == 19)
                    DatePicker(tr("Value"), selection: Binding(
                        get: { formatter.date(from: value) ?? Date() },
                        set: { value = formatter.string(from: $0) }
                    ), displayedComponents: kind == .date ? [.date] : [.date, .hourAndMinute])
                case .list:
                    Section(tr("Items (one per line)")) {
                        TextEditor(text: $value).frame(minHeight: 100).accessibilityLabel(tr("List"))
                    }
                case .number:
                    TextField(tr("Value"), text: $value).autocorrectionDisabled()
                case .text:
                    TextField(tr("Value"), text: $value, axis: .vertical).lineLimit(1...5)
                }
                if let original = draft.original {
                    Button(tr("Delete Property"), role: .destructive) { deleting = true }
                        .confirmationDialog(tr("Delete “{0}”?", original.name), isPresented: $deleting) {
                            Button(tr("Delete"), role: .destructive) { submit(remove: true) }
                        }
                }
                if !problem.isEmpty { Text(problem).foregroundStyle(.danger) }
            }
            .formStyle(.grouped)
            .navigationTitle(draft.original == nil ? tr("Add Property") : tr("Edit Property"))
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(tr("Cancel")) { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button(tr("Apply")) { submit() }.disabled(name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }
        .disabled(saving).interactiveDismissDisabled(saving)
        #if os(macOS)
        .frame(width: 440, height: 370)
        #endif
    }

    private func submit(remove: Bool = false) {
        guard !saving else { return }
        saving = true
        Task { @MainActor in
            defer { saving = false }
            do {
                let key = remove ? draft.original?.name ?? name : name
                try await draft.snapshot.apply(to: desk, name: key, kind: kind.rawValue, value: value,
                                               originalName: draft.original?.name, remove: remove)
                dismiss()
            } catch { problem = error.localizedDescription }
        }
    }
}
