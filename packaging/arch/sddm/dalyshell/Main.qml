import QtQuick
import QtQuick.Controls as Controls

Rectangle {
    id: root
    width: 1920
    height: 1080
    color: "#0D0E12"

    readonly property color accentColor: (config && config.accentColor) ? config.accentColor : "#A78BFA"
    readonly property color surfaceColor: (config && config.surfaceColor) ? config.surfaceColor : "#131419"
    readonly property color textColor: (config && config.textColor) ? config.textColor : "#F0F1F4"
    readonly property color mutedColor: (config && config.mutedColor) ? config.mutedColor : "#8E93A0"
    readonly property string uiFont: (config && config.fontFamily) ? config.fontFamily : "Inter"

    function doLogin() {
        errorLabel.text = ""
        var idx = sessionBox.currentIndex >= 0 ? sessionBox.currentIndex : 0
        sddm.login(userInput.text, passInput.text, idx)
    }

    Image {
        id: bgImage
        anchors.fill: parent
        source: (config && config.background) ? config.background : ""
        fillMode: Image.PreserveAspectCrop
        visible: status === Image.Ready
    }

    Rectangle {
        anchors.fill: parent
        color: "#880B0C10"
        visible: bgImage.visible
    }

    // Center Clock + Clean Flat Dark Login Stack (1:1 with DalyLock)
    Column {
        anchors.centerIn: parent
        spacing: 28
        width: 312

        Column {
            anchors.horizontalCenter: parent.horizontalCenter
            spacing: 6

            Text {
                id: clockTime
                anchors.horizontalCenter: parent.horizontalCenter
                text: Qt.formatTime(new Date(), "HH:mm")
                font.family: uiFont
                font.pixelSize: 74
                font.weight: Font.DemiBold
                color: textColor
            }

            Text {
                id: clockDate
                anchors.horizontalCenter: parent.horizontalCenter
                text: Qt.formatDate(new Date(), "dddd, dd MMMM")
                font.family: uiFont
                font.pixelSize: 15
                color: mutedColor
            }
        }

        Timer {
            interval: 1000
            running: true
            repeat: true
            onTriggered: {
                var d = new Date()
                clockTime.text = Qt.formatTime(d, "HH:mm")
                clockDate.text = Qt.formatDate(d, "dddd, dd MMMM")
            }
        }

        Column {
            width: parent.width
            spacing: 10

            Controls.TextField {
                id: userInput
                width: parent.width
                height: 44
                text: userModel.lastUser
                placeholderText: "Username"
                font.family: uiFont
                font.pixelSize: 13
                color: textColor
                placeholderTextColor: mutedColor
                leftPadding: 14
                rightPadding: 14
                selectByMouse: true
                background: Rectangle {
                    radius: 10
                    color: Qt.rgba(0.095, 0.10, 0.13, 0.94)
                    border.width: 1
                    border.color: userInput.activeFocus ? accentColor : Qt.rgba(1, 1, 1, 0.08)
                }
                Keys.onReturnPressed: passInput.forceActiveFocus()
                Keys.onEnterPressed: passInput.forceActiveFocus()
            }

            Controls.TextField {
                id: passInput
                width: parent.width
                height: 44
                echoMode: TextInput.Password
                placeholderText: "Password"
                font.family: uiFont
                font.pixelSize: 13
                color: textColor
                placeholderTextColor: mutedColor
                leftPadding: 14
                rightPadding: 44
                focus: true
                selectByMouse: true
                background: Rectangle {
                    radius: 10
                    color: Qt.rgba(0.095, 0.10, 0.13, 0.94)
                    border.width: 1
                    border.color: passInput.activeFocus ? accentColor : Qt.rgba(1, 1, 1, 0.08)
                }
                Keys.onReturnPressed: root.doLogin()
                Keys.onEnterPressed: root.doLogin()

                Rectangle {
                    anchors.right: parent.right
                    anchors.rightMargin: 6
                    anchors.verticalCenter: parent.verticalCenter
                    width: 32
                    height: 32
                    radius: 7
                    color: submitMouse.containsMouse ? accentColor : Qt.rgba(1, 1, 1, 0.08)

                    Text {
                        anchors.centerIn: parent
                        text: "→"
                        font.family: uiFont
                        font.pixelSize: 15
                        font.weight: Font.Medium
                        color: submitMouse.containsMouse ? "#0D0E12" : textColor
                    }

                    MouseArea {
                        id: submitMouse
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: root.doLogin()
                    }
                }
            }

            Text {
                id: errorLabel
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                font.family: uiFont
                font.pixelSize: 12
                color: "#F87171"
                visible: text.length > 0
            }
        }
    }

    // Minimal Bottom Bar: Session Selector + Power Actions
    Row {
        anchors.bottom: parent.bottom
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottomMargin: 28
        spacing: 10

        Controls.ComboBox {
            id: sessionBox
            width: 184
            height: 34
            model: sessionModel
            textRole: "name"
            currentIndex: sessionModel.lastIndex >= 0 ? sessionModel.lastIndex : 0
            font.family: uiFont
            font.pixelSize: 12

            background: Rectangle {
                radius: 8
                color: Qt.rgba(0.095, 0.10, 0.13, 0.90)
                border.width: 1
                border.color: sessionBox.activeFocus ? accentColor : Qt.rgba(1, 1, 1, 0.08)
            }

            contentItem: Text {
                leftPadding: 12
                rightPadding: 26
                text: sessionBox.displayText
                font: sessionBox.font
                color: textColor
                verticalAlignment: Text.AlignVCenter
                elide: Text.ElideRight
            }

            indicator: Text {
                anchors.right: parent.right
                anchors.rightMargin: 10
                anchors.verticalCenter: parent.verticalCenter
                text: "▾"
                font.pixelSize: 11
                color: mutedColor
            }

            delegate: Controls.ItemDelegate {
                id: sessionDelegate
                width: sessionBox.width
                height: 32
                highlighted: sessionBox.highlightedIndex === index
                contentItem: Text {
                    text: model.name
                    font.family: uiFont
                    font.pixelSize: 12
                    color: sessionDelegate.highlighted ? textColor : mutedColor
                    verticalAlignment: Text.AlignVCenter
                    elide: Text.ElideRight
                    leftPadding: 8
                }
                background: Rectangle {
                    radius: 6
                    color: sessionDelegate.highlighted ? Qt.rgba(1, 1, 1, 0.08) : "transparent"
                }
            }

            popup: Controls.Popup {
                y: -implicitHeight - 6
                width: sessionBox.width
                padding: 4
                contentItem: ListView {
                    clip: true
                    implicitHeight: contentHeight
                    model: sessionBox.popup.visible ? sessionBox.delegateModel : null
                    currentIndex: sessionBox.highlightedIndex
                }
                background: Rectangle {
                    radius: 10
                    color: surfaceColor
                    border.width: 1
                    border.color: Qt.rgba(1, 1, 1, 0.09)
                }
            }
        }

        Repeater {
            model: [
                { label: "Sleep", action: "suspend", danger: false },
                { label: "Reboot", action: "reboot", danger: false },
                { label: "Power Off", action: "powerOff", danger: true }
            ]

            delegate: Rectangle {
                id: actionBtn
                width: btnLabel.implicitWidth + 24
                height: 34
                radius: 8
                color: btnMouse.containsMouse
                    ? Qt.rgba(1, 1, 1, 0.10)
                    : Qt.rgba(0.095, 0.10, 0.13, 0.90)
                border.width: 1
                border.color: Qt.rgba(1, 1, 1, 0.08)

                Text {
                    id: btnLabel
                    anchors.centerIn: parent
                    text: modelData.label
                    font.family: uiFont
                    font.pixelSize: 12
                    color: modelData.danger ? "#F87171" : (btnMouse.containsMouse ? textColor : mutedColor)
                }

                MouseArea {
                    id: btnMouse
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        if (modelData.action === "suspend") sddm.suspend()
                        else if (modelData.action === "reboot") sddm.reboot()
                        else if (modelData.action === "powerOff") sddm.powerOff()
                    }
                }
            }
        }
    }

    Connections {
        target: sddm
        function onLoginFailed() {
            errorLabel.text = "Authentication failed"
            passInput.text = ""
            passInput.forceActiveFocus()
        }
    }

    Component.onCompleted: {
        if (userInput.text.length === 0) {
            userInput.forceActiveFocus()
        } else {
            passInput.forceActiveFocus()
        }
    }
}
