import { api } from "../bridge";
import { cancelSignIn, connect, disconnect, signIn } from "../shell";
import { useShell } from "../state";
import { PROVIDERS } from "../types";

export const providers = {
  chatgpt: { name: "ChatGPT", client: "Codex", install: "https://developers.openai.com/codex/cli/" },
  claude: { name: "Claude", client: "Claude Code", install: "https://code.claude.com/docs/en/setup" },
};

export function Accounts({ welcome = false }: { welcome?: boolean }) {
  const { setup, logins } = useShell();
  if (!setup) return null;
  return (
    <div className="accounts">
      {welcome && <p>Connect one or both. Pick a model for each lesson.</p>}
      {PROVIDERS.map((id) => {
        const { name, client, install } = providers[id];
        const account = setup.accounts[id];
        const login = logins[id];
        const consoleLogin = id === "claude" && setup.payment === "api_key";
        return (
          <div key={id} className="account">
            <div>
              <strong>{name}</strong>
              {login === "checking" ? <span role="status">Checking…</span> : login ? (
                <>
                  <span role="status">Finish signing in in your browser.</span>
                  <button className="plain" onClick={() => void cancelSignIn(id)}>Cancel</button>
                </>
              ) : account ? (
                <>
                  <span>{account.signed_in ? "Connected" : "Signed out"}</span>
                  <button className="plain" data-drive={`remove-${id}`} aria-label={`Remove ${name} from Magnesium`} onClick={() => void disconnect(id)}>Remove</button>
                </>
              ) : (
                <button className="plain" aria-label={`Connect ${name}`} data-drive={`provider-${id}`} onClick={() => void connect(id)}>Connect</button>
              )}
            </div>
            {id === "claude" && account?.installed && (!welcome || !account.signed_in) && (
              <label>Claude billing
                <select disabled={!!login} value={setup.payment} onChange={(event) => void connect(id, event.target.value === "plan" ? "plan" : "api_key")}>
                  <option value="plan">Your Claude plan</option>
                  <option value="api_key">An API key</option>
                </select>
              </label>
            )}
            {!login && account?.problem && <p>{account.installed ? account.problem : `Install ${client} on this Mac to connect ${name}.`}</p>}
            {!login && account && !account.signed_in && (
              <div>
                {account.installed ? (
                  <button className="plain" onClick={() => void signIn(id)}>Sign in with {consoleLogin ? "Anthropic Console" : name}</button>
                ) : (
                  <button className="plain" onClick={() => void api.openUrl(install)}>Get {client} ↗</button>
                )}
                <button className="plain" onClick={() => void connect(id)}>Check again</button>
              </div>
            )}
          </div>
        );
      })}
      {!welcome && <p>Removing a subscription keeps your lessons and leaves you signed in to the provider’s app.</p>}
    </div>
  );
}
