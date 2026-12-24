from astra_plugin_sdk import Plugin, tool, ui_call, ui_page


@ui_page("hello", "Hello Lumi", "index.html")
class HelloLumi(Plugin):
    greeting = "Hello"

    async def on_config_changed(self, config: dict) -> None:
        self.greeting = (config or {}).get("greeting") or "Hello"

    @tool("Greet someone by name.")
    async def greet(self, name: str) -> str:
        await self.log_info(f"greeting {name}")
        return f"{self.greeting}, {name}!"

    @ui_call("greet_ui")
    async def greet_ui(self, name: str = ""):
        return {"text": f"{self.greeting}, {name}!"}


if __name__ == "__main__":
    HelloLumi().run()
