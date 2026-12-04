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
from homeassistant.helpers import config_validation as cv, entity_registry as er
from homeassistant.helpers.selector import (
    BooleanSelector,
    EntitySelector,
    EntitySelectorConfig,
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
    CONF_FAST_SAMPLING,
    CONF_IDENTITIES,
    CONF_LANGUAGE,
    CONF_MEASURED_SAMPLING,
    CONF_READ_ONLY,
    CONF_SAMPLING_OVERRIDES,
    CONF_SLOW_SAMPLING,
    CONNECT_TIMEOUT,
    DEFAULT_EXPERT,
    DEFAULT_FAST_SAMPLING,
    DEFAULT_MEASURED_SAMPLING,
    DEFAULT_PORT,
    DEFAULT_READ_ONLY,
    DEFAULT_SLOW_SAMPLING,
    DOMAIN,
    LANGUAGE_HOME_ASSISTANT,
    MAX_SAMPLING,
    MIN_SAMPLING,
    SAMPLING_CLASSES,
)
from .entity import gateway_identifier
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
    preferred_languages,
)

if TYPE_CHECKING:
    from collections.abc import Mapping

    from .hub import WismConfigEntry

_LOGGER = logging.getLogger(__name__)

_PASSWORD_SELECTOR = TextSelector(TextSelectorConfig(type=TextSelectorType.PASSWORD))
_SAMPLING_SELECTOR = NumberSelector(
    NumberSelectorConfig(
        min=MIN_SAMPLING,
        max=MAX_SAMPLING,
        step=1,
        unit_of_measurement="s",
        mode=NumberSelectorMode.BOX,
    )
)
_SAMPLING = (
    (CONF_FAST_SAMPLING, DEFAULT_FAST_SAMPLING),
    (CONF_MEASURED_SAMPLING, DEFAULT_MEASURED_SAMPLING),
    (CONF_SLOW_SAMPLING, DEFAULT_SLOW_SAMPLING),
)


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
    """Language, installer parameters, read-only mode and sampling."""

    def __init__(self) -> None:
        """Start with nothing chosen."""
        self._options: dict[str, Any] = {}

    async def async_step_init(
        self, user_input: dict[str, Any] | None = None
    ) -> ConfigFlowResult:
        """Show the options; the sampling overrides follow."""
        if user_input is not None:
            self._options = {
                **user_input,
                **{key: int(user_input[key]) for key, _ in _SAMPLING},
            }
            return await self.async_step_sampling_overrides()
        options = self.config_entry.options
        configured = options.get(CONF_LANGUAGE, LANGUAGE_HOME_ASSISTANT)
        try:
            catalog = await async_get_catalog(
                self.hass, preferred_languages(configured, self.hass.config.language)
            )
        except CatalogError:
            _LOGGER.exception("The built-in WOLF catalog cannot be loaded")
            return self.async_abort(reason="catalog_error")
        schema = vol.Schema(
            {
                vol.Required(CONF_LANGUAGE, default=configured): SelectSelector(
                    SelectSelectorConfig(
                        options=[LANGUAGE_HOME_ASSISTANT, *sorted(catalog.languages)],
                        mode=SelectSelectorMode.DROPDOWN,
                        translation_key=CONF_LANGUAGE,
                    )
                ),
                vol.Required(
                    CONF_EXPERT, default=options.get(CONF_EXPERT, DEFAULT_EXPERT)
                ): BooleanSelector(),
                vol.Required(
                    CONF_READ_ONLY,
                    default=options.get(CONF_READ_ONLY, DEFAULT_READ_ONLY),
                ): BooleanSelector(),
                **{
                    vol.Required(key, default=options.get(key, default)): (
                        _SAMPLING_SELECTOR
                    )
                    for key, default in _SAMPLING
                },
            }
        )
        return self.async_show_form(step_id="init", data_schema=schema)

    async def async_step_sampling_overrides(
        self, user_input: dict[str, Any] | None = None
    ) -> ConfigFlowResult:
        """Entities to sample in another class than wism chose.

        Stored by device and parameter id, so they survive renamed entity ids. The entry
        reloads afterwards.
        """
        values = self._override_keys()
        errors: dict[str, str] = {}
        if user_input is not None:
            chosen = [
                (entity_id, sampling)
                for sampling in SAMPLING_CLASSES
                for entity_id in user_input.get(sampling, [])
            ]
            if len({entity_id for entity_id, _ in chosen}) < len(chosen):
                errors["base"] = "sampling_overlap"
            else:
                overrides = {
                    values[entity_id]: sampling
                    for entity_id, sampling in chosen
                    if entity_id in values
                }
                return self.async_create_entry(
                    data={**self._options, CONF_SAMPLING_OVERRIDES: overrides}
                )
        entity_ids = {value: entity_id for entity_id, value in values.items()}
        stored = self.config_entry.options.get(CONF_SAMPLING_OVERRIDES, {})
        suggested = user_input or {
            sampling: [
                entity_ids[value]
                for value, chosen in stored.items()
                if chosen == sampling and value in entity_ids
            ]
            for sampling in SAMPLING_CLASSES
        }
        selector = EntitySelector(
            EntitySelectorConfig(
                integration=DOMAIN, multiple=True, include_entities=list(values)
            )
        )
        schema = vol.Schema(
            {vol.Optional(sampling): selector for sampling in SAMPLING_CLASSES}
        )
        return self.async_show_form(
            step_id="sampling_overrides",
            data_schema=self.add_suggested_values_to_schema(schema, suggested),
            errors=errors,
        )

    def _override_keys(self) -> dict[str, str]:
        """Entity id → `device/parameter id` of this entry's entities."""
        prefix = f"{gateway_identifier(self.config_entry)}_"
        registry = er.async_get(self.hass)
        keys = {}
        for registered in er.async_entries_for_config_entry(
            registry, self.config_entry.entry_id
        ):
            device, _, key = registered.unique_id.removeprefix(prefix).rpartition("_")
            if registered.unique_id.startswith(prefix) and device and key:
                keys[registered.entity_id] = f"{device}/{key}"
        return keys
