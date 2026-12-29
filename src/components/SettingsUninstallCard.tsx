import { platformDisplayName } from "../lib/platformInfo";
interface SettingsUninstallCardProps {
  onOpenUninstallDialog: () => void;
}

export function SettingsUninstallCard({
  onOpenUninstallDialog,
}: SettingsUninstallCardProps) {
  return (
    <article className="soft-card panel-card">
      <div className="panel-card__header">
        <div>
          <h3>Uninstall</h3>
          <p>
            Reverses {platformDisplayName()} changes: removes routing hooks,
            managed runtime storage, app state, login item, known Keychain
            entries, and managed config blocks. {platformDisplayName()} will quit
            when done.
          </p>
        </div>
        <button
          className="secondary-button secondary-button--small"
          onClick={onOpenUninstallDialog}
          type="button"
        >
          Uninstall {platformDisplayName()}
        </button>
      </div>
    </article>
  );
}
