import { api } from "../bridge";
import { connect, disconnect, signIn } from "../shell";
import { useShell } from "../state";
import { PROVIDERS } from "../types";

export const providers = {
  chatgpt: { name: "ChatGPT", client: "Codex", install: "https://developers.openai.com/codex/cli/" },
  claude: { name: "Claude", client: "Claude Code", install: "https://code.claude.com/docs/en/setup" },
};

export function Accounts({ welcome = false }: { welcome?: boolean }) {
  const { setup, checkingAccount, signingIn } = useShell();
  if (!setup) return null;
  return (
    <div className="accounts">
      {welcome && <p>Connect one or both. Pick a model for each lesson.</p>}
      {PROVIDERS.map((id) => {
        const { name, client, install } = providers[id];
        const account = setup.accounts[id];
        const busy = !!(checkingAccount ?? signingIn);
        return (
          <div key={id} className="account">
            <div>
              <strong>{name}</strong>
              {account?.signed_in && <span>Connected</span>}
              {checkingAccount === id ? <span role="status">Checking…</span> : signingIn === id ? <span role="status">Finish signing in in your browser.</span> : account?.signed_in ? (
                <button className="plain" disabled={busy} data-drive={`remove-${id}`} aria-label={`Remove ${name} from Magnesium`} onClick={() => void disconnect(id)}>Remove</button>
              ) : (
                <>
                  {account && (!account.installed ? (
                    <button className="plain" onClick={() => void api.openUrl(install)}>Get {client} ↗</button>
                  ) : (
                    <button className="plain" disabled={busy} onClick={() => void signIn(id)}>Sign in with {name}</button>
                  ))}
                  <button className="plain" disabled={busy} aria-label={`${account ? "Check" : "Connect"} ${name}`} data-drive={`provider-${id}`} onClick={() => void connect(id)}>{account ? "Check again" : "Connect"}</button>
                </>
              )}
            </div>
            {account?.problem && <p>{account.installed ? account.problem : `Install ${client} on this Mac to connect ${name}.`}</p>}
          </div>
        );
      })}
      {!welcome && <p>Remove disconnects the subscription from Magnesium only. Your saved lessons stay here.</p>}
    </div>
  );
}
