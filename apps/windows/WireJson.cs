using System.Text.Json;
using System.Text.Json.Serialization;

namespace Sanukite.Desktop;

// Declare all native reply shapes at build time. Credentials and session files
// retain their original PascalCase names; the bridge returns camelCase.
[JsonSourceGenerationOptions(PropertyNameCaseInsensitive = true, GenerationMode = JsonSourceGenerationMode.Metadata)]
[JsonSerializable(typeof(Preferences))]
[JsonSerializable(typeof(JsonElement))]
[JsonSerializable(typeof(Note))]
[JsonSerializable(typeof(Revision[]))]
[JsonSerializable(typeof(MatchPage))]
[JsonSerializable(typeof(Parsed))]
[JsonSerializable(typeof(Proposal))]
[JsonSerializable(typeof(Proposal[]))]
[JsonSerializable(typeof(Plugin))]
[JsonSerializable(typeof(Pairing))]
[JsonSerializable(typeof(Authorization))]
[JsonSerializable(typeof(UpdatedKey))]
[JsonSerializable(typeof(SyncResult))]
[JsonSerializable(typeof(SyncPreview))]
[JsonSerializable(typeof(SyncDetails))]
[JsonSerializable(typeof(Conflict[]))]
[JsonSerializable(typeof(AgentList))]
[JsonSerializable(typeof(Reading))]
[JsonSerializable(typeof(ResourceId))]
[JsonSerializable(typeof(Attached))]
[JsonSerializable(typeof(Candidate[]))]
[JsonSerializable(typeof(AttachmentFile))]
[JsonSerializable(typeof(AppInfo))]
[JsonSerializable(typeof(AppAsset))]
[JsonSerializable(typeof(AppState))]
[JsonSerializable(typeof(AppNote))]
[JsonSerializable(typeof(Row[]))]
[JsonSerializable(typeof(string[]))]
[JsonSerializable(typeof(Workspace.CloudVersion[]))]
[JsonSerializable(typeof(Workspace.CloudText))]
[JsonSerializable(typeof(Workspace.Managed))]
[JsonSerializable(typeof(Workspace.PaymentUrl))]
[JsonSerializable(typeof(Workspace.CloudKey))]
[JsonSerializable(typeof(Workspace.Profile))]
[JsonSerializable(typeof(Workspace.RenameResult))]
internal partial class WireJson : JsonSerializerContext { }
