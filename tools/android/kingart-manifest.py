"""Use the shared Android configuration for the single-ABI Kingartstudio APK."""

from pathlib import Path
import sys
import xml.etree.ElementTree as ET

import yaml

ANDROID = "http://schemas.android.com/apk/res/android"
ET.register_namespace("android", ANDROID)


def add(parent, tag, **attributes):
    return ET.SubElement(
        parent,
        tag,
        {
            f"{{{ANDROID}}}{key}": str(value).lower() if isinstance(value, bool) else str(value)
            for key, value in attributes.items()
        },
    )


source, destination = map(Path, sys.argv[1:])
config = yaml.safe_load(source.read_text())["android"]["manifest"]
package = config["package"]
root = ET.Element(
    "manifest",
    {
        "package": package,
        f"{{{ANDROID}}}versionName": config["version_name"],
        f"{{{ANDROID}}}versionCode": str(config["version_code"]),
    },
)
sdk = config["sdk"]
add(root, "uses-sdk", minSdkVersion=sdk["min_sdk_version"], targetSdkVersion=sdk["target_sdk_version"])

for permission in config["uses_permission"]:
    attributes = {"name": permission["name"]}
    if "max_sdk_version" in permission:
        attributes["maxSdkVersion"] = permission["max_sdk_version"]
    add(root, "uses-permission", **attributes)
for feature in config["uses_feature"]:
    add(root, "uses-feature", **feature)

config_app = config["application"]
app = add(
    root, "application",
    label=config_app["label"], icon="@drawable/app_icon", theme=config_app["theme"],
    hasCode=config_app["has_code"], extractNativeLibs=True,
)
for item in config_app["activities"]:
    activity = add(
        app, "activity", name=item["name"], exported=True,
        screenOrientation=item["orientation"], launchMode=item["launch_mode"],
        configChanges=item["config_changes"], windowSoftInputMode=item["window_soft_input_mode"],
    )
    add(activity, "meta-data", name="android.app.lib_name", value="rustudio_android")
    for meta in item["meta_data"]:
        add(activity, "meta-data", **meta)
    launcher = add(activity, "intent-filter")
    add(launcher, "action", name="android.intent.action.MAIN")
    add(launcher, "category", name="android.intent.category.LAUNCHER")
    for intent in item["intent_filters"]:
        # Separate filters keep the MIME-type requirement on content URIs only.
        for data in intent["data"]:
            android_filter = add(activity, "intent-filter")
            for action in intent["actions"]:
                add(android_filter, "action", name=action)
            for category in intent["categories"]:
                add(android_filter, "category", name=category)
            attributes = {"scheme": data["scheme"], "pathPattern": data["path_pattern"]}
            if data.get("mime_type"):
                attributes["mimeType"] = data["mime_type"]
            add(android_filter, "data", **attributes)

java_package = config_app["activities"][0]["name"].rsplit(".", 1)[0]
provider = add(
    app, "provider", name=f"{java_package}.RustudioDocumentsProvider",
    authorities=f"{package}.documents", exported=True, grantUriPermissions=True,
    permission="android.permission.MANAGE_DOCUMENTS",
)
add(add(provider, "intent-filter"), "action", name="android.content.action.DOCUMENTS_PROVIDER")
add(
    app, "service", name=f"{java_package}.McpForegroundService",
    exported=False, stopWithTask=True, foregroundServiceType="dataSync",
)
ET.indent(root)
ET.ElementTree(root).write(destination, encoding="utf-8", xml_declaration=True)
