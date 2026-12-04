"""Config flow: gateway address and password, reauth, options."""

from __future__ import annotations

import logging
from typing import TYPE_CHECKING, Any

from homeassistant.config_entries import (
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
from .helpers import async_close_quietly, resolve_language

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
    }
)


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

    async def async_step_user(
        self, user_input: dict[str, Any] | None = None
    ) -> ConfigFlowResult:
        """Ask for address and password and check them on the gateway."""
        errors: dict[str, str] = {}
        if user_input is not None:
            host = user_input[CONF_HOST]
            # A configured gateway is busy with its entry; a second client would be refused.
            self._async_abort_entries_match(
                {CONF_HOST: host, CONF_PORT: user_input[CONF_PORT]}
            )
            info, errors = await _async_validate(
                host, user_input[CONF_PORT], user_input[CONF_PASSWORD]
            )
            if info is not None:
                await self.async_set_unique_id(info.identity)
                self._abort_if_unique_id_configured(
                    updates={CONF_HOST: host, CONF_PORT: user_input[CONF_PORT]}
                )
                return self.async_create_entry(
                    title=f"WOLF {info.type}", data=user_input
                )
        return self.async_show_form(
            step_id="user",
            data_schema=self.add_suggested_values_to_schema(
                _USER_SCHEMA,
                {k: v for k, v in (user_input or {}).items() if k != CONF_PASSWORD},
            ),
            errors=errors,
        )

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
                await self.async_set_unique_id(info.identity)
                self._abort_if_unique_id_mismatch(reason="wrong_gateway")
                return self.async_update_reload_and_abort(
                    entry, data_updates={CONF_PASSWORD: user_input[CONF_PASSWORD]}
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
        """Change the gateway's address; it must still be the same gateway."""
        entry = self._get_reconfigure_entry()
        errors: dict[str, str] = {}
        if user_input is not None:
            host, port = user_input[CONF_HOST], user_input[CONF_PORT]
            for other in self._async_current_entries(include_ignore=False):
                if other.entry_id != entry.entry_id and (
                    other.data.get(CONF_HOST),
                    other.data.get(CONF_PORT),
                ) == (host, port):
                    return self.async_abort(reason="already_configured")
            # The gateway accepts one client, and this entry may be it: hand the session
            # back while checking, and reconnect afterwards whatever the outcome.
            if entry.state is ConfigEntryState.LOADED:
                await self.hass.config_entries.async_unload(entry.entry_id)
            info, errors = await _async_validate(host, port, entry.data[CONF_PASSWORD])
            if info is not None:
                if info.identity == entry.unique_id:
                    return self.async_update_reload_and_abort(
                        entry, data_updates={CONF_HOST: host, CONF_PORT: port}
                    )
                errors = {"base": "wrong_gateway"}
            self.hass.config_entries.async_schedule_reload(entry.entry_id)
        return self.async_show_form(
            step_id="reconfigure",
            data_schema=self.add_suggested_values_to_schema(
                _RECONFIGURE_SCHEMA, user_input or entry.data
            ),
            errors=errors,
        )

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
