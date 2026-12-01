import LeptosKitBridge
import SwiftUI

struct WatchControl: Equatable, Identifiable {
    enum Kind {
        case text
        case button
    }

    let id: Int
    let kind: Kind
    let text: String
    let accessibilityLabel: String?
    let enabled: Bool
    let color: UInt32?
    let background: UInt32?
    let fontSize: CGFloat?
    let weight: String?
}

/// Projects the guest's ordered view tree onto the controls used by Quant's WatchScreen.
struct WatchPresentation {
    private struct Node {
        let kind: String
        var props: WidgetProps
        var children: [Int] = []
    }

    private var root: Int?
    private var nodes: [Int: Node] = [:]

    mutating func apply(_ transaction: Transaction) throws {
        for change in transaction.mutations {
            if let item = change.create, let kind = item.kind {
                nodes[item.id] = Node(kind: kind, props: item.props)
            }
            if let item = change.updateProps {
                nodes[item.id]?.props = item.props
            }
            if let edge = change.removeChild {
                nodes[edge.parent]?.children.removeAll { $0 == edge.child }
            }
            if let edge = change.insertChild {
                guard let parent = nodes[edge.parent], let index = edge.index,
                      parent.children.indices.contains(index) || index == parent.children.count
                else {
                    throw NativeAppError(message: "Invalid watch view insertion.")
                }
                nodes[edge.parent]?.children.insert(edge.child, at: index)
            }
            if let item = change.delete {
                nodes.removeValue(forKey: item.id)
            }
        }

        if let root = transaction.root {
            self.root = root
        }
    }

    func controls() throws -> [WatchControl]? {
        guard let root else { return nil }
        var pending = [root]
        var visited = Set<Int>()
        var controls: [WatchControl] = []

        while let id = pending.popLast() {
            guard let node = nodes[id], visited.insert(id).inserted else {
                throw NativeAppError(message: "Invalid watch view tree.")
            }
            guard node.props.hidden != true else { continue }

            let kind: WatchControl.Kind
            switch node.kind {
            case "view", "scroll_view":
                pending.append(contentsOf: node.children.reversed())
                continue
            case "text":
                kind = .text
            case "button":
                kind = .button
            default:
                throw NativeAppError(message: "Unsupported watch view: \(node.kind).")
            }
            let props = node.props
            controls.append(WatchControl(
                id: id, kind: kind, text: props.text ?? "", accessibilityLabel: props.accessibilityLabel,
                enabled: props.enabled != false, color: props.color, background: props.background,
                fontSize: props.fontSize, weight: props.fontWeight
            ))
        }

        return controls
    }
}

struct QuantWatchScreen: View {
    let controls: [WatchControl]
    let press: (WatchControl) -> Void

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(controls) { control in
                    switch control.kind {
                    case .text:
                        Text(verbatim: control.text)
                            .font(textFont(control.fontSize).weight(fontWeight(control.weight)))
                            .foregroundStyle(control.color.map(Color.init(rgba:)) ?? .primary)
                            .accessibilityLabel(Text(verbatim: control.accessibilityLabel ?? control.text))
                            .accessibilityAddTraits((control.fontSize ?? 0) >= 16 ? .isHeader : [])
                    case .button:
                        Button {
                            press(control)
                        } label: {
                            Text(verbatim: control.text)
                                .font(.footnote.weight(.semibold))
                                .foregroundStyle(control.color.map(Color.init(rgba:)) ?? .primary)
                                .fixedSize(horizontal: false, vertical: true)
                                .frame(maxWidth: .infinity, minHeight: 44)
                        }
                        .buttonStyle(.borderedProminent)
                        .tint(control.background.map(Color.init(rgba:)) ?? .accentColor)
                        .disabled(!control.enabled)
                        .accessibilityLabel(Text(verbatim: control.accessibilityLabel ?? control.text))
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 6)
            .padding(.vertical, 8)
        }
    }

    private func textFont(_ size: CGFloat?) -> Font {
        switch size ?? 12 {
        case 16...: .headline
        case 12...: .footnote
        default: .caption2
        }
    }

    private func fontWeight(_ weight: String?) -> Font.Weight {
        switch weight {
        case "bold": .bold
        case "semibold": .semibold
        case "medium": .medium
        default: .regular
        }
    }
}

private extension Color {
    init(rgba: UInt32) {
        self.init(
            red: Double((rgba >> 24) & 255) / 255,
            green: Double((rgba >> 16) & 255) / 255,
            blue: Double((rgba >> 8) & 255) / 255,
            opacity: Double(rgba & 255) / 255
        )
    }
}
