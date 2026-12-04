"""Config flow: gateway address and password, reauth, options."""

from __future__ import annotations

import asyncio
import ipaddress
import logging
import socket
from typing import TYPE_CHECKING, Any

from homeassistant.config_entries import (
    ConfigEntry,
    ConfigEntryState,
    ConfigFlow,
    ConfigFlowResult,
    OptionsFlowWithReload,
)
from homeassistant.const import CONF_HOST, CONF_PASSWORD, CONF_PORT
from homeassistant.core import callback
from homeassistant.helpers import config_validation as cv
from homeassistant.helpers.selector import (
    BooleanSelector,
    NumberSelector,
    NumberSelectorConfig,
    NumberSelectorMode,
    SelectSelector,
    SelectSelectorConfig,
    SelectSelectorMode,
    TextSelector,
    TextSelectorConfig,
    TextSelectorType,
)
import probatio as vol

from .const import (
    CONF_EXPERT,
    CONF_IDENTITIES,
    CONF_LANGUAGE,
    CONF_POLL_INTERVAL,
    CONF_READ_ONLY,
    CONNECT_TIMEOUT,
    DEFAULT_EXPERT,
    DEFAULT_POLL_INTERVAL,
    DEFAULT_PORT,
    DEFAULT_READ_ONLY,
    DOMAIN,
    MAX_POLL_INTERVAL,
    MIN_POLL_INTERVAL,
)
from .gateway import (
    REASON_BUSY,
    REASON_INVALID_CREDENTIALS,
    CatalogError,
    GatewayInfo,
    LogonRefused,
    TlsError,
    WismError,
    async_connect,
    async_get_catalog,
)
from .helpers import (
    async_close_quietly,
    identities_data,
    is_same_gateway,
    resolve_language,
)

if TYPE_CHECKING:
    from collections.abc import Mapping

    from .hub import WismConfigEntry

_LOGGER = logging.getLogger(__name__)

_PASSWORD_SELECTOR = TextSelector(TextSelectorConfig(type=TextSelectorType.PASSWORD))


_USER_SCHEMA = vol.Schema(
    {
        vol.Required(CONF_HOST): str,
        vol.Required(CONF_PORT, default=DEFAULT_PORT): cv.port,
        vol.Required(CONF_PASSWORD): _PASSWORD_SELECTOR,
    }
)

_RECONFIGURE_SCHEMA = vol.Schema(
    {
        vol.Required(CONF_HOST): str,
        vol.Required(CONF_PORT, default=DEFAULT_PORT): cv.port,
        # Empty: keep the stored password.
        vol.Optional(CONF_PASSWORD): _PASSWORD_SELECTOR,
    }
)

# How long resolving a host name for the duplicate check may take.
_RESOLVE_TIMEOUT = 5.0


async def _async_resolve(host: str) -> set[str]:
    """The addresses of `host`; the name itself if it does not resolve."""
    try:
        return {str(ipaddress.ip_address(host))}
    except ValueError:
        pass
    # RFC 6761: names under .invalid never resolve (the library's test gateways use them).
    if host.rstrip(".").lower().endswith(".invalid"):
        return {host}
    try:
        async with asyncio.timeout(_RESOLVE_TIMEOUT):
            infos = await asyncio.get_running_loop().getaddrinfo(
                host, None, type=socket.SOCK_STREAM
            )
    except OSError, TimeoutError:
        return {host}
    return {str(info[4][0]) for info in infos} or {host}


async def _async_validate(
    host: str, port: int, password: str
) -> tuple[GatewayInfo | None, dict[str, str]]:
    """Log on once and hand the session back; the gateway accepts one client."""
    try:
        gateway = await async_connect(host, port, password, CONNECT_TIMEOUT)
    except LogonRefused as err:
        if err.reason == REASON_INVALID_CREDENTIALS:
            return None, {"base": "invalid_auth"}
        if err.reason == REASON_BUSY:
            return None, {"base": "already_connected"}
        return None, {"base": "cannot_connect"}
    except TlsError:
        return None, {"base": "tls_error"}
    except WismError:
        return None, {"base": "cannot_connect"}
    except Exception:
        _LOGGER.exception("Unexpected error while connecting to the gateway")
        return None, {"base": "unknown"}
    info = gateway.info
    await async_close_quietly(gateway)
    return info, {}


class WismConfigFlow(ConfigFlow, domain=DOMAIN):
    """Set up a WOLF ISM7 / WOLF Link gateway."""

    VERSION = 1
    MINOR_VERSION = 1

    # Reconfigure: the entry unloaded to hand the gateway to the flow, reloaded when the
    # flow ends (finished, aborted, closed or cancelled).
    _unloaded_entry_id: str | None = None

    async def async_step_user(
        self, user_input: dict[str, Any] | None = None
    ) -> ConfigFlowResult:
        """Ask for address and password and check them on the gateway."""
        errors: dict[str, str] = {}
        if user_input is not None:
            host, port = user_input[CONF_HOST], user_input[CONF_PORT]
            # A configured gateway is busy with its entry; a second client would be refused,
            # and one from this process waits for the entry's session (per address).
            self._async_abort_entries_match({CONF_HOST: host, CONF_PORT: port})
            if await self._async_address_configured(host, port):
                return self.async_abort(reason="already_configured")
            info, errors = await _async_validate(host, port, user_input[CONF_PASSWORD])
            if info is not None:
                for entry in self._async_current_entries(include_ignore=False):
                    if is_same_gateway(entry, info):
                        return self.async_update_reload_and_abort(
                            entry,
                            data_updates={CONF_HOST: host, CONF_PORT: port},
                            reason="already_configured",
                        )
                await self.async_set_unique_id(info.identity)
                self._abort_if_unique_id_configured()
                return self.async_create_entry(
                    title=f"WOLF {info.type}",
                    data={**user_input, CONF_IDENTITIES: list(info.identities)},
                )
        return self.async_show_form(
            step_id="user",
            data_schema=self.add_suggested_values_to_schema(
                _USER_SCHEMA,
                {k: v for k, v in (user_input or {}).items() if k != CONF_PASSWORD},
            ),
            errors=errors,
        )

    async def _async_address_configured(self, host: str, port: int) -> bool:
        """Whether `host` resolves to the address of a configured gateway."""
        entries = [
            entry
            for entry in self._async_current_entries(include_ignore=False)
            if entry.data.get(CONF_PORT) == port
        ]
        if not entries:
            return False
        addresses = await _async_resolve(host)
        for entry in entries:
            if not addresses.isdisjoint(await _async_resolve(entry.data[CONF_HOST])):
                return True
        return False

    async def async_step_reauth(
        self, entry_data: Mapping[str, Any]
    ) -> ConfigFlowResult:
        """The gateway refused the stored password."""
        return await self.async_step_reauth_confirm()

    async def async_step_reauth_confirm(
        self, user_input: dict[str, Any] | None = None
    ) -> ConfigFlowResult:
        """Ask for the new password."""
        entry = self._get_reauth_entry()
        errors: dict[str, str] = {}
        if user_input is not None:
            info, errors = await _async_validate(
                entry.data[CONF_HOST], entry.data[CONF_PORT], user_input[CONF_PASSWORD]
            )
            if info is not None:
                if not is_same_gateway(entry, info):
                    return self.async_abort(reason="wrong_gateway")
                return self.async_update_reload_and_abort(
                    entry,
                    data_updates={
                        CONF_PASSWORD: user_input[CONF_PASSWORD],
                        **identities_data(entry, info),
                    },
                )
        return self.async_show_form(
            step_id="reauth_confirm",
            data_schema=vol.Schema({vol.Required(CONF_PASSWORD): _PASSWORD_SELECTOR}),
            description_placeholders={"host": entry.data[CONF_HOST]},
            errors=errors,
        )

    async def async_step_reconfigure(
        self, user_input: dict[str, Any] | None = None
    ) -> ConfigFlowResult:
        """Change the gateway's address (and password); it must be the same gateway."""
        entry = self._get_reconfigure_entry()
        errors: dict[str, str] = {}
        if user_input is not None:
            host, port = user_input[CONF_HOST], user_input[CONF_PORT]
            password = user_input.get(CONF_PASSWORD) or entry.data[CONF_PASSWORD]
            for other in self._async_current_entries(include_ignore=False):
                if other.entry_id != entry.entry_id and (
                    other.data.get(CONF_HOST),
                    other.data.get(CONF_PORT),
                ) == (host, port):
                    return self.async_abort(reason="already_configured")
            try:
                await self._async_hand_over(entry)
                info, errors = await _async_validate(host, port, password)
            except asyncio.CancelledError:
                # The browser went away: no flow end will tell us to reconnect the entry.
                self._async_reload_unloaded()
                raise
            if info is not None:
                if is_same_gateway(entry, info):
                    self.hass.config_entries.async_update_entry(
                        entry,
                        data={
                            **entry.data,
                            CONF_HOST: host,
                            CONF_PORT: port,
                            CONF_PASSWORD: password,
                            **identities_data(entry, info),
                        },
                    )
                    # Reloaded when the flow ends (async_remove), loaded before or not.
                    self._unloaded_entry_id = entry.entry_id
                    return self.async_abort(reason="reconfigure_successful")
                errors = {"base": "wrong_gateway"}
        return self.async_show_form(
            step_id="reconfigure",
            data_schema=self.add_suggested_values_to_schema(
                _RECONFIGURE_SCHEMA,
                {
                    k: v
                    for k, v in (user_input or entry.data).items()
                    if k != CONF_PASSWORD
                },
            ),
            errors=errors,
        )

    async def _async_hand_over(self, entry: ConfigEntry) -> None:
        """Unload the entry if it holds the gateway's session or may take it.

        The gateway accepts one client, and the library one session per address and
        process: the check would wait for the entry otherwise. The entry is reloaded when
        the flow ends, not after each attempt, so a second attempt finds the gateway free.
        """
        if entry.state is ConfigEntryState.SETUP_IN_PROGRESS:
            # Unloading is not allowed during setup; wait for it.
            async with entry.setup_lock:
                pass
        if entry.state in (ConfigEntryState.LOADED, ConfigEntryState.SETUP_RETRY):
            self._unloaded_entry_id = entry.entry_id
            await self.hass.config_entries.async_unload(entry.entry_id)

    @callback
    def _async_reload_unloaded(self) -> None:
        if (entry_id := self._unloaded_entry_id) is not None:
            self._unloaded_entry_id = None
            self.hass.config_entries.async_schedule_reload(entry_id)

    @callback
    def async_remove(self) -> None:
        """The flow ended: reconnect an entry that reconfigure unloaded."""
        self._async_reload_unloaded()

    @staticmethod
    @callback
    def async_get_options_flow(config_entry: WismConfigEntry) -> WismOptionsFlow:
        """Options of a configured gateway."""
        return WismOptionsFlow()


class WismOptionsFlow(OptionsFlowWithReload):
    """Language, poll interval, installer parameters and read-only mode."""

    async def async_step_init(
        self, user_input: dict[str, Any] | None = None
    ) -> ConfigFlowResult:
        """Show and store the options; the entry reloads afterwards."""
        if user_input is not None:
            return self.async_create_entry(
                data={
                    **user_input,
                    CONF_POLL_INTERVAL: int(user_input[CONF_POLL_INTERVAL]),
                }
            )
        try:
            catalog = await async_get_catalog(self.hass)
        except CatalogError:
            _LOGGER.exception("The built-in WOLF catalog cannot be loaded")
            return self.async_abort(reason="catalog_error")
        options = self.config_entry.options
        language = resolve_language(
            options.get(CONF_LANGUAGE), self.hass.config.language, catalog.languages
        )
        schema = vol.Schema(
            {
                vol.Required(CONF_LANGUAGE, default=language): SelectSelector(
                    SelectSelectorConfig(
                        options=sorted(catalog.languages),
                        mode=SelectSelectorMode.DROPDOWN,
                    )
                ),
                vol.Required(
                    CONF_POLL_INTERVAL,
                    default=options.get(CONF_POLL_INTERVAL, DEFAULT_POLL_INTERVAL),
                ): NumberSelector(
                    NumberSelectorConfig(
                        min=MIN_POLL_INTERVAL,
                        max=MAX_POLL_INTERVAL,
                        step=1,
                        unit_of_measurement="s",
                        mode=NumberSelectorMode.BOX,
                    )
                ),
                vol.Required(
                    CONF_EXPERT, default=options.get(CONF_EXPERT, DEFAULT_EXPERT)
                ): BooleanSelector(),
                vol.Required(
                    CONF_READ_ONLY,
                    default=options.get(CONF_READ_ONLY, DEFAULT_READ_ONLY),
                ): BooleanSelector(),
            }
        )
        return self.async_show_form(step_id="init", data_schema=schema)
