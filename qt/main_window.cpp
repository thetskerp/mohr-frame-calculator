#include "main_window.h"
#include "geometry_editor.h"
#include "property_editor.h"
#include "epure_product_dialog.h"
#include "stiffness_editor.h"
#include "theme.h"

#include <QActionGroup>
#include <QCheckBox>
#include <QComboBox>
#include <QColorDialog>
#include <QDialog>
#include <QDialogButtonBox>
#include <QDir>
#include <QElapsedTimer>
#include <QDockWidget>
#include <QDoubleSpinBox>
#include <QEvent>
#include <QFileDialog>
#include <QFileInfo>
#include <QFontDatabase>
#include <QFormLayout>
#include <QHeaderView>
#include <QHBoxLayout>
#include <QLabel>
#include <QLineEdit>
#include <QMenuBar>
#include <QMessageBox>
#include <QPushButton>
#include <QRegularExpression>
#include <QRegularExpressionValidator>
#include <QSettings>
#include <QSet>
#include <QStandardPaths>
#include <QScrollArea>
#include <QScrollBar>
#include <QSignalBlocker>
#include <QSpinBox>
#include <QSplitter>
#include <QStatusBar>
#include <QTabWidget>
#include <QTableWidget>
#include <QTextEdit>
#include <QThread>
#include <QTimer>
#include <QTreeWidget>
#include <QVBoxLayout>

#include <algorithm>
#include <array>
#include <cmath>
#include <limits>
#include <tuple>
#include <stdexcept>

static QString qs(const rust::String &s) {
  return QString::fromUtf8(s.data(), static_cast<qsizetype>(s.size()));
}
static std::string utf8(const QString &s) {
  const QByteArray bytes = s.toUtf8();
  return std::string(bytes.constData(), static_cast<size_t>(bytes.size()));
}
// Щелчок по числу выделяет всё значение: новое число можно сразу напечатать.
class EditableNumber final : public QDoubleSpinBox {
public:
  EditableNumber() { lineEdit()->installEventFilter(this); }

protected:
  bool eventFilter(QObject *watched, QEvent *event) override {
    if (watched == lineEdit() && event->type() == QEvent::MouseButtonRelease) {
      // Выделяем после штатной обработки щелчка, которая устанавливает курсор.
      QTimer::singleShot(0, this, [this] { lineEdit()->selectAll(); });
    }
    return QDoubleSpinBox::eventFilter(watched, event);
  }
};

static QDoubleSpinBox *number(double value = 0, int decimals = 6) {
  auto *w = new EditableNumber;
  w->setRange(-1e15, 1e15); w->setDecimals(decimals);
  w->setValue(value); w->setSingleStep(0.1);
  return w;
}
static QComboBox *choice(const QStringList &items, int index = 0) {
  auto *w = new QComboBox;
  w->addItems(items);
  w->setCurrentIndex(std::clamp(index, 0, static_cast<int>(items.size())-1));
  return w;
}
static QString cell(QTableWidget *table, int row, int col) {
  auto *item = table->item(row, col);
  return item ? item->text().trimmed() : QString();
}

static QString equationSubscript(int value) {
  static const QString digits[] = {QStringLiteral("₀"), QStringLiteral("₁"),
    QStringLiteral("₂"), QStringLiteral("₃"), QStringLiteral("₄"),
    QStringLiteral("₅"), QStringLiteral("₆"), QStringLiteral("₇"),
    QStringLiteral("₈"), QStringLiteral("₉")};
  QString result;
  for (const QChar digit : QString::number(value))
    result += digits[digit.digitValue()];
  return result;
}

static QString canonicalEquationSystem(int count, bool force, bool thermal, bool kinematic) {
  QStringList rows;
  for (int row = 1; row <= count; ++row) {
    QStringList terms;
    for (int column = 1; column <= count; ++column)
      terms << QStringLiteral("δ%1%2·X%2")
        .arg(equationSubscript(row), equationSubscript(column));
    if (force) terms << QStringLiteral("Δ%1P").arg(equationSubscript(row));
    if (thermal) terms << QStringLiteral("Δ%1t").arg(equationSubscript(row));
    if (kinematic) terms << QStringLiteral("Δ%1c").arg(equationSubscript(row));
    const QString brace = count == 1 ? QStringLiteral("{")
      : row == 1 ? QStringLiteral("⎧")
      : row == count ? QStringLiteral("⎩") : QStringLiteral("⎪");
    rows << brace + QStringLiteral("  ") + terms.join(QStringLiteral(" + "))
      + QStringLiteral(" = 0");
  }
  return rows.join(QLatin1Char('\n'));
}
static void put(QTableWidget *table, int row, int col, const QString &value) {
  table->setItem(row, col, new QTableWidgetItem(value));
}
static QString fmt(double value, int decimals) {
  return QString::number(value, 'f', decimals);
}
static QString coefficientFmt(double value, int decimals, bool educationalRounding) {
  if (educationalRounding)
    return fmt(std::abs(value) < 0.005 ? 0.0 : value, 2);
  return value != 0.0 && std::abs(value) < 0.5 * std::pow(10.0, -decimals)
    ? QString::number(value, 'g', 5) : fmt(value, decimals);
}
static QString forceUnknownExpression(const mohr::Document &document, int index,
                                      int decimals, bool educationalRounding) {
  QString expression = QStringLiteral("X%1 = %2")
    .arg(equationSubscript(index + 1), coefficientFmt(
      mohr::document_force_method_redundant_component(document, 3, index),
      decimals, educationalRounding));
  for (const auto &component : mohr::document_force_method_components(document)) {
    const int stage = component.stage == 5 ? 8 : component.stage == 6 ? 9 : -1;
    if (stage < 0) continue;
    const double value = mohr::document_force_method_redundant_component(document, stage, index);
    if (value == 0.0) continue;
    const QString prefix = QStringLiteral("Коэффициент при ");
    const QString label = qs(component.label).section(QLatin1Char(':'), 0, 0);
    const QString symbol = label.startsWith(prefix) ? label.mid(prefix.size()) : label;
    expression += value < 0.0 ? QStringLiteral(" − ") : QStringLiteral(" + ");
    expression += QStringLiteral("(%1)·%2")
      .arg(coefficientFmt(std::abs(value), decimals, educationalRounding), symbol);
  }
  return expression;
}
static ViewColors themeColors(int choice) {
  ViewColors colors;
  if (darkTheme(choice)) return colors;
  colors.canvas = QColor("#ffffff");
  colors.frame = QColor("#25313e");
  colors.secondary = QColor("#506070");
  colors.dimensions = QColor("#69798a");
  colors.loads = QColor("#c62828");
  colors.reactions = QColor("#007f79");
  colors.diagrams = QColor("#a84f00");
  colors.supports = QColor("#0067b2");
  colors.motions = QColor("#008a79");
  colors.temperatures = QColor("#a85600");
  return colors;
}

class FemWorker final : public QThread {
public:
  explicit FemWorker(rust::Box<mohr::Document> snapshot, QObject *parent)
      : QThread(parent), result(std::move(snapshot)) {}
  rust::Box<mohr::Document> result;
  QString error;
  double solveMs = 0;
protected:
  void run() override {
    QElapsedTimer timer;
    timer.start();
    try { mohr::document_solve_fem(*result); }
    catch (const std::exception &ex) { error = QString::fromUtf8(ex.what()); }
    solveMs = timer.nsecsElapsed() / 1.0e6;
  }
};

MainWindow::MainWindow(QWidget *parent)
  : QMainWindow(parent), document_(mohr::new_document()) {
  setupUi();
  refresh();
  restoreUiSettings();
  connect(QApplication::styleHints(), &QStyleHints::colorSchemeChanged, this, [this] {
    if (themeIndex_ != 0) return;
    applyTheme(0);
    if (!customColors_) colors_ = themeColors(0);
    for (auto *view : views_) view->setColors(colors_);
    if (forceUnitSchemeView_) forceUnitSchemeView_->setColors(colors_);
    refreshScene();
  });
}
MainWindow::~MainWindow() {
  if (worker_) worker_->wait();
  saveUiSettings();
}
void MainWindow::showError(const QString &message) {
  QMessageBox::warning(this, tr("Mohr Frame"), message);
  statusBar()->showMessage(message, 10000);
}
void MainWindow::setupUi() {
  resize(1450, 900);
  setDockOptions(AllowNestedDocks | AllowTabbedDocks | AnimatedDocks);
  auto *projectMenu = menuBar()->addMenu(tr("Файл"));
  auto addAction = [this](QMenu *menu, const QString &label, auto handler,
                          const QKeySequence &shortcut = QKeySequence()) {
    QAction *a = menu->addAction(label);
    if (!shortcut.isEmpty()) a->setShortcut(shortcut);
    connect(a, &QAction::triggered, this, handler);
    return a;
  };
  addAction(projectMenu, tr("Новый"), [this] { newProject(); }, QKeySequence::New);
  addAction(projectMenu, tr("Открыть…"), [this] { openProject(); }, QKeySequence::Open);
  addAction(projectMenu, tr("Сохранить"), [this] { saveProject(false); }, QKeySequence::Save);
  addAction(projectMenu, tr("Сохранить как…"), [this] { saveProject(true); }, QKeySequence::SaveAs);
  projectMenu->addSeparator();
  addAction(projectMenu, tr("Импорт Excel…"), [this] { importProject(true); });
  addAction(projectMenu, tr("Импорт CSV (папка)…"), [this] { importProject(false); });
  projectMenu->addSeparator();
  exportWordAction_ = addAction(projectMenu, tr("Экспорт отчёта в Word…"),
                                [this] { exportWord(); });
  projectMenu->addSeparator();
  addAction(projectMenu, tr("Настройки…"), [this] { settingsEditor(); });
  auto *editMenu = menuBar()->addMenu(tr("Редактирование"));
  addAction(editMenu, tr("Табличное задание точек и стержней…"), [this] { geometryEditor(); });
  addAction(editMenu, tr("Наборы жёсткости E, A, I…"),
            [this] { stiffnessEditor(0); });
  addAction(editMenu, tr("Коэффициенты α…"),
            [this] { stiffnessEditor(1); });
  addAction(editMenu, tr("Назначение свойств стержням…"),
            [this] { stiffnessEditor(2); });
  auto *legacyProperties = editMenu->addMenu(tr("Совместимость со старыми проектами"));
  addAction(legacyProperties, tr("Наборы EI и α старого формата…"),
            [this] { propertyEditor(); });
  addAction(editMenu, tr("Смещения опор…"), [this] { motionEditor(); });
  auto *computeMenu = menuBar()->addMenu(tr("Расчёт"));
  addAction(computeMenu, tr("Рассчитать МКЭ"), [this] { solveFem(); });
  floorAction_ = addAction(computeMenu, tr("Построить поэтажную схему"), [this] { solveFloor(); });
  auto *auxiliaryMenu = menuBar()->addMenu(tr("Вспомогательные расчёты"));
  addAction(auxiliaryMenu, tr("Перемножение эпюр…"), [this] {
    EpureProductDialog dialog(this);
    dialog.exec();
  });
  auto *viewMenu = menuBar()->addMenu(tr("Вид"));
  addAction(viewMenu, tr("Вписать схему"), [this] {
    for (auto *view : views_) view->resetView();
    if (forceUnitSchemeView_) forceUnitSchemeView_->resetView();
    if (forceSumView_) forceSumView_->resetView();
    if (forceContributionView_) forceContributionView_->resetView();
  });
  auto *values = viewMenu->addAction(tr("Показывать ординаты"));
  values->setCheckable(true); values->setChecked(true);
  connect(values, &QAction::toggled, this, [this](bool v) {
    showValues_ = v; for (auto *view : views_) view->setShowValues(v);
    if (forceUnitSchemeView_) forceUnitSchemeView_->setShowValues(v);
    if (forceSumView_) forceSumView_->setShowValues(v);
    if (forceContributionView_) forceContributionView_->setShowValues(v);
  });
  showTemperaturesAction_ = viewMenu->addAction(tr("Показывать температуры на схеме"));
  showTemperaturesAction_->setCheckable(true);
  connect(showTemperaturesAction_, &QAction::toggled, this, [this](bool visible) {
    showTemperatures_ = visible;
    refreshScene();
  });
  viewMenu->addSeparator();

  tabs_ = new QTabWidget;
  setCentralWidget(tabs_);
  for (int i = 0; i < 14; ++i) views_[i] = new FrameView;
  for (int i : {0, 1, 6}) views_[i]->setShowDimensions(true);
  views_[4]->setDiagramOnly(true);
  views_[5]->setDiagramOnly(true);
  views_[8]->setDiagramOnly(true);
  for (int i : {11, 12, 13}) {
    views_[i]->setDiagramOnly(true);
    views_[i]->setUseLocalAxesForDiagram(true);
  }
  views_[12]->setShowLoadsOnDiagram(true);
  views_[4]->setUseLocalAxesForDiagram(true);
  for (int i : {1, 2, 5}) views_[i]->setUseLocalAxesForDiagram(true);
  views_[7]->setShowLocalAxes(true);
  views_[8]->setUseLocalAxesForDiagram(true);
  const QStringList tabNames = {tr("Схема и эпюры"), tr("Силовое перемещение"),
    tr("Температурное перемещение"), tr("Кинематическое перемещение"), tr("Расчёт рамы МКЭ")};
  for (int i = 0; i < 5; ++i) {
    auto *page = new QWidget;
    auto *layout = new QVBoxLayout(page);
    layout->setContentsMargins(4, 4, 4, 4);
    layout->setSpacing(4);
    QWidget *manualControls = nullptr;
    if (i == 3) {
      auto *controls = new QHBoxLayout;
      controls->addWidget(new QLabel(tr("Смещения опор · перемещение от −ΣRᵢcᵢ")));
      controls->addStretch();
      auto *edit = new QPushButton(tr("Смещения опор…"));
      controls->addWidget(edit);
      connect(edit, &QPushButton::clicked, this, [this] { motionEditor(); });
      layout->addLayout(controls);
    }
    if (i < 3 || i == 4) {
      auto *controlsWidget = new QWidget;
      auto *controls = new QHBoxLayout(controlsWidget);
      controls->setContentsMargins(4, 0, 4, 0);
      if (i < 3) {
        auto *label = new QLabel(tr("Эпюра на холсте:"));
        QStringList fields = {
          tr("Грузовая · изгибающий момент M"),
          tr("Грузовая · продольная сила N"), tr("Грузовая · поперечная сила Q"),
          tr("Единичная · момент mₓ (перемещение X)"),
          tr("Единичная · момент mᵧ (перемещение Y)"),
          tr("Единичная · момент mφ (поворот)"),
          tr("Единичная · продольная сила nₓ (перемещение X)"),
          tr("Единичная · продольная сила nᵧ (перемещение Y)"),
          tr("Единичная · продольная сила nφ (поворот)")};
        if (i != 0) fields.prepend(tr("Расчётная схема без эпюры"));
        auto *diagram = choice(fields, manualFields_[i] + (i != 0));
        controls->addWidget(label);
        controls->addWidget(diagram, 1);
        connect(diagram, &QComboBox::currentIndexChanged, this, [this, i](int index) {
          const int view = i == 0 ? 5 : i;
          const int key = i == 0 ? 500 : i * 100;
          diagramHeights_[key + manualFields_[i]] = views_[view]->diagramHeight();
          manualFields_[i] = index - (i != 0);
          refreshScene();
          views_[view]->setDiagramHeight(diagramHeights_.value(key + manualFields_[i], 1.0));
        });
      } else {
        calcSummary_ = new QLabel;
        calcSummary_->setWordWrap(true);
        controls->addWidget(calcSummary_, 1);
        calcOptionsButton_ = new QPushButton(tr("Состав расчёта ▾"));
        controls->addWidget(calcOptionsButton_);
        auto *solveButton = new QPushButton(tr("Рассчитать МКЭ"));
        controls->addWidget(solveButton);
        connect(solveButton, &QPushButton::clicked, this, [this] { solveFem(); });
        exportButton_ = new QPushButton(tr("Экспорт в Word…"));
        controls->addWidget(exportButton_);
        connect(exportButton_, &QPushButton::clicked, this, [this] { exportWord(); });

        calcOptions_ = new QWidget;
        auto *optionsLayout = new QVBoxLayout(calcOptions_);
        optionsLayout->setContentsMargins(10, 4, 10, 7);
        auto *groups = new QHBoxLayout;
        auto *directions = new QWidget;
        auto *directionsLayout = new QVBoxLayout(directions);
        directionsLayout->addWidget(new QLabel(tr("Искомые перемещения")));
        auto *directionChecks = new QHBoxLayout;
        unitX_ = new QCheckBox("X"); unitY_ = new QCheckBox("Y");
        unitPhi_ = new QCheckBox("φ");
        for (auto *box : {unitX_, unitY_, unitPhi_}) directionChecks->addWidget(box);
        directionsLayout->addLayout(directionChecks);
        groups->addWidget(directions);
        auto *effects = new QWidget;
        auto *effectsLayout = new QVBoxLayout(effects);
        effectsLayout->addWidget(new QLabel(tr("Включить в расчёт и отчёт")));
        auto *effectChecks = new QHBoxLayout;
        forceEffect_ = new QCheckBox(tr("Силовое"));
        thermalEffect_ = new QCheckBox(tr("Температурное"));
        kinematicEffect_ = new QCheckBox(tr("Кинематическое"));
        for (auto *box : {forceEffect_, thermalEffect_, kinematicEffect_})
          effectChecks->addWidget(box);
        effectsLayout->addLayout(effectChecks);
        groups->addWidget(effects, 1);
        optionsLayout->addLayout(groups);
        auto *reportNote = new QLabel(tr("В отчёт всегда входят схема, реакции и грузовые эпюры. "
                                         "Можно снять все X/Y/φ для расчёта только грузовой системы. "
                                         "Единичные системы и перемещения добавляются для выбранных направлений и воздействий."));
        reportNote->setWordWrap(true);
        optionsLayout->addWidget(reportNote);
        calcOptions_->hide();
        connect(calcOptionsButton_, &QPushButton::clicked, this, [this] {
          const bool open = calcOptions_->isHidden();
          calcOptions_->setVisible(open);
          calcOptionsButton_->setText(open ? tr("Скрыть состав ▴") : tr("Состав расчёта ▾"));
        });
        auto selectionChanged = [this] {
          mohr::document_set_effects(*document_, forceEffect_->isChecked(),
            thermalEffect_->isChecked(), kinematicEffect_->isChecked());
          mohr::document_set_unit_selection(*document_, unitX_->isChecked(),
            unitY_->isChecked(), unitPhi_->isChecked());
          femSolved_ = false;
          refresh();
        };
        for (auto *box : {unitX_, unitY_, unitPhi_, forceEffect_, thermalEffect_, kinematicEffect_})
          connect(box, &QCheckBox::toggled, this, selectionChanged);

        femResultControls_ = new QWidget;
        auto *resultControls = new QHBoxLayout(femResultControls_);
        resultControls->setContentsMargins(4, 0, 4, 0);
        resultControls->addWidget(new QLabel(tr("Расчётная система:")));
        femCaseChoice_ = new QComboBox;
        resultControls->addWidget(femCaseChoice_, 1);
        resultControls->addWidget(new QLabel(tr("Эпюра:")));
        auto *femField = choice({tr("Изгибающий момент M"),
          tr("Продольная сила N"), tr("Поперечная сила Q")});
        resultControls->addWidget(femField, 1);
        connect(femCaseChoice_, &QComboBox::currentIndexChanged, this, [this](int index) {
          if (index < 0) return;
          diagramHeights_[400 + femCase_*10 + femField_] = views_[4]->diagramHeight();
          femCase_ = femCaseChoice_->itemData(index).toInt(); refreshScene();
          views_[4]->setDiagramHeight(diagramHeights_.value(400 + femCase_*10 + femField_, 1.0));
        });
        connect(femField, &QComboBox::currentIndexChanged, this, [this](int index) {
          diagramHeights_[400 + femCase_*10 + femField_] = views_[4]->diagramHeight();
          femField_ = index; refreshScene();
          views_[4]->setDiagramHeight(diagramHeights_.value(400 + femCase_*10 + femField_, 1.0));
        });
      }
      if (i == 0) manualControls = controlsWidget;
      else {
        layout->addWidget(controlsWidget);
        if (i == 4) {
          layout->addWidget(calcOptions_);
          layout->addWidget(femResultControls_);
        }
      }
    }
    if (i == 0) {
      manualSceneTabs_ = new QTabWidget;
      auto *diagramPage = new QWidget;
      auto *diagramLayout = new QVBoxLayout(diagramPage);
      diagramLayout->setContentsMargins(0, 4, 0, 0);
      diagramLayout->addWidget(manualControls);
      diagramLayout->addWidget(views_[5], 1);
      manualSceneTabs_->addTab(views_[0], tr("Расчётная схема"));
      auto *axesPage = new QWidget;
      axisPage_ = axesPage;
      auto *axesLayout = new QVBoxLayout(axesPage);
      axesLayout->setContentsMargins(0, 4, 0, 0);
      auto *axesControls = new QHBoxLayout;
      axesControls->addWidget(new QLabel(tr("Стержень:")));
      axisRodChoice_ = new QComboBox;
      axesControls->addWidget(axisRodChoice_, 1);
      auto *invertAxes = new QPushButton(tr("Развернуть X/Y"));
      auto *resetAxes = new QPushButton(tr("Сбросить инверсию"));
      axesControls->addWidget(invertAxes);
      axesControls->addWidget(resetAxes);
      axesLayout->addLayout(axesControls);
      axisDescription_ = new QLabel(tr("Выберите стержень на схеме или в списке."));
      axesLayout->addWidget(axisDescription_);
      axesLayout->addWidget(views_[7], 1);
      manualSceneTabs_->addTab(diagramPage, tr("Эпюры"));
      auto *floorPage = new QWidget;
      auto *floorLayout = new QVBoxLayout(floorPage);
      floorLayout->setContentsMargins(0, 4, 0, 0);
      auto *floorControls = new QHBoxLayout;
      auto *floorSolve = new QPushButton(tr("Построить и рассчитать"));
      floorControls->addWidget(floorSolve);
      connect(floorSolve, &QPushButton::clicked, this, [this] { solveFloor(); });
      floorControls->addWidget(new QLabel(tr("Нумерация участков:")));
      auto *floorSide = choice({tr("Справа налево"), tr("Слева направо")});
      floorSideChoice_ = floorSide;
      floorControls->addWidget(floorSide);
      connect(floorSide, &QComboBox::currentIndexChanged, this, [this](int index) {
        floorFromRight_ = index == 0; refreshScene(); refreshResults();
      });
      floorControls->addWidget(new QLabel(tr("Горизонтальная связь подвешенного участка:")));
      auto *floorPin = choice({tr("На правом конце"), tr("На левом конце")});
      floorPinChoice_ = floorPin;
      floorControls->addWidget(floorPin);
      connect(floorPin, &QComboBox::currentIndexChanged, this, [this](int index) {
        floorPinOnRight_ = index == 0; refreshScene();
      });
      floorControls->addStretch();
      floorLayout->addLayout(floorControls);
      floorTabs_ = new QTabWidget;
      floorSchemeView_ = new FloorSchemeView;
      floorTabs_->addTab(floorSchemeView_, tr("Участки и передача сил"));
      auto *floorDiagramPage = new QWidget;
      auto *floorDiagramLayout = new QVBoxLayout(floorDiagramPage);
      floorDiagramLayout->setContentsMargins(0, 4, 0, 0);
      auto *diagramControls = new QHBoxLayout;
      diagramControls->addWidget(new QLabel(tr("Эпюра:")));
      auto *floorDiagram = choice({tr("Изгибающий момент M"), tr("Поперечная сила Q")});
      diagramControls->addWidget(floorDiagram);
      diagramControls->addStretch();
      floorDiagramLayout->addLayout(diagramControls);
      floorDiagramLayout->addWidget(views_[8], 1);
      floorTabs_->addTab(floorDiagramPage, tr("Эпюры M / Q"));
      connect(floorDiagram, &QComboBox::currentIndexChanged, this, [this](int index) {
        diagramHeights_[800 + floorField_] = views_[8]->diagramHeight();
        floorField_ = index; refreshScene();
        views_[8]->setDiagramHeight(diagramHeights_.value(800 + floorField_, 1.0));
      });
      floorLayout->addWidget(floorTabs_, 1);
      manualSceneTabs_->addTab(floorPage, tr("Поэтажная схема"));
      connect(manualSceneTabs_, &QTabWidget::currentChanged, this, [this] { refreshResults(); });
      connect(axisRodChoice_, &QComboBox::currentIndexChanged, this, [this](int index) {
        if (index >= 0) selectObject(true, index);
      });
      connect(invertAxes, &QPushButton::clicked, this, [this] {
        const int index = axisRodChoice_->currentIndex();
        const auto rods = mohr::document_rods(*document_);
        if (index < 0 || index >= static_cast<int>(rods.size())) return;
        try {
          mohr::document_set_local_axis_inverted(*document_, index, !rods[index].local_axis_inverted);
          femSolved_ = false;
          refresh();
        } catch (const std::exception &e) { showError(e.what()); }
      });
      connect(resetAxes, &QPushButton::clicked, this, [this] {
        const int index = axisRodChoice_->currentIndex();
        if (index < 0) return;
        try {
          mohr::document_set_local_axis_inverted(*document_, index, false);
          femSolved_ = false;
          refresh();
        } catch (const std::exception &e) { showError(e.what()); }
      });
      layout->addWidget(manualSceneTabs_, 1);
    } else if (i == 4) {
      femSceneTabs_ = new QTabWidget;
      femSceneTabs_->addTab(views_[6], tr("Расчётная схема"));
      femSceneTabs_->addTab(axisPage_, tr("Местные оси"));
      femSceneTabs_->addTab(views_[4], tr("Эпюры M / N / Q"));
      layout->addWidget(femSceneTabs_, 1);
    } else {
      layout->addWidget(views_[i], 1);
    }
    tabs_->addTab(page, tabNames[i]);
  }
  {
    auto *page = new QWidget;
    auto *layout = new QVBoxLayout(page);
    layout->setContentsMargins(4, 4, 4, 4);
    auto *controls = new QHBoxLayout;
    forceDegree_ = new QLabel(tr("Выберите основную систему"));
    controls->addWidget(forceDegree_, 1);
    auto *forceOptionsButton = new QPushButton(tr("Состав расчёта ▾"));
    controls->addWidget(forceOptionsButton);
    forceOptions_ = new QWidget;
    auto *optionsLayout = new QVBoxLayout(forceOptions_);
    optionsLayout->addWidget(new QLabel(tr("Воздействия для метода сил")));
    auto *effectRow = new QHBoxLayout;
    forceForce_ = new QCheckBox(tr("Силовое"));
    forceThermal_ = new QCheckBox(tr("Температурное"));
    forceKinematic_ = new QCheckBox(tr("Кинематическое"));
    forceForce_->setChecked(true);
    for (auto *option : {forceForce_, forceThermal_, forceKinematic_})
      effectRow->addWidget(option);
    effectRow->addStretch();
    optionsLayout->addLayout(effectRow);
    auto *methodRow = new QHBoxLayout;
    forceEducational_ = new QCheckBox(tr("Учебный расчёт: округлять каждый шаг до 0,01"));
    forceSymmetry_ = new QCheckBox(tr("Проверить симметрию"));
    forceAxial_ = new QCheckBox(tr("Учитывать N·n/EA"));
    for (auto *option : {forceEducational_, forceSymmetry_, forceAxial_})
      methodRow->addWidget(option);
    methodRow->addStretch();
    optionsLayout->addLayout(methodRow);
    forceOptions_->hide();
    connect(forceOptionsButton, &QPushButton::clicked, this, [this, forceOptionsButton] {
      const bool open = forceOptions_->isHidden();
      forceOptions_->setVisible(open);
      forceOptionsButton->setText(open ? tr("Скрыть состав ▴") : tr("Состав расчёта ▾"));
    });
    for (auto *option : {forceEducational_, forceSymmetry_, forceAxial_,
                         forceForce_, forceThermal_, forceKinematic_})
      connect(option, &QCheckBox::toggled, this, [this] {
        forceMethodSolved_ = false;
        refreshForceMethodViews();
      });
    auto *solve = new QPushButton(tr("Рассчитать методом сил"));
    controls->addWidget(solve);
    connect(solve, &QPushButton::clicked, this, [this] { solveForceMethod(); });
    auto *exportMethod = new QPushButton(tr("Отчёт метода сил…"));
    controls->addWidget(exportMethod);
    connect(exportMethod, &QPushButton::clicked, this, [this] {
      if (!forceMethodSolved_) { showError(tr("Сначала выполните метод сил")); return; }
      if (qs(mohr::document_path(*document_)).isEmpty() && !saveProject(false)) return;
      try {
        const QString path = qs(mohr::document_export_force_method_word(
          *document_, forceReportDiagrams()));
        statusBar()->showMessage(tr("Отчёт сохранён: ") + path, 15000);
      } catch (const std::exception &error) { showError(QString::fromUtf8(error.what())); }
    });
    layout->addLayout(controls);
    layout->addWidget(forceOptions_);
    forceMethodTabs_ = new QTabWidget;
    forceMethodTabs_->addTab(views_[9], tr("Схема"));

    auto *primaryPage = new QWidget;
    auto *primaryLayout = new QVBoxLayout(primaryPage);
    auto *primaryNote = new QLabel(tr("Замените лишние опорные связи и, при необходимости, разрежьте внутренний шарнир или стержень. "
                                   "Отделяемую ветвь задавайте названиями стержней через запятую. "
                                   "Совпадающие узлы разреза на схеме слегка разнесены только для наглядности. "
                                   "Осевой разрез двухшарнирного стержня не учитывает механическое удлинение L/EA; свободное температурное удлинение учитывается. Результат может отличаться от МКЭ с конечной EA. "
                                   "Полный разрез обычного стержня вводит две пары сил и пару моментов в выбранном сечении. "
                                   "Силовые, температурные и кинематические воздействия выбираются в составе расчёта метода сил."));
    primaryNote->setWordWrap(true);
    primaryLayout->addWidget(primaryNote);
    forceSupportTable_ = new QTableWidget;
    forceSupportTable_->setColumnCount(4);
    forceSupportTable_->setHorizontalHeaderLabels({tr("Узел"), tr("Исходная опора"),
      tr("Опора основной системы"), tr("Нормаль, °")});
    forceSupportTable_->horizontalHeader()->setSectionResizeMode(QHeaderView::Stretch);
    forceSupportTable_->setMaximumHeight(190);
    primaryLayout->addWidget(forceSupportTable_);
    forceHingeTable_ = new QTableWidget;
    forceHingeTable_->setColumnCount(4);
    forceHingeTable_->setHorizontalHeaderLabels({tr("Внутренний шарнир"),
      tr("Примыкающие стержни"), tr("Разрез: пары X и Y"),
      tr("Стержни отделяемой ветви")});
    forceHingeTable_->horizontalHeader()->setSectionResizeMode(0, QHeaderView::ResizeToContents);
    forceHingeTable_->horizontalHeader()->setSectionResizeMode(1, QHeaderView::Stretch);
    forceHingeTable_->horizontalHeader()->setSectionResizeMode(2, QHeaderView::ResizeToContents);
    forceHingeTable_->horizontalHeader()->setSectionResizeMode(3, QHeaderView::Stretch);
    forceHingeTable_->setMaximumHeight(150);
    primaryLayout->addWidget(forceHingeTable_);
    primaryLayout->addWidget(new QLabel(tr(
      "Отметьте разрез шарнира. На обеих сторонах появятся противоположные пары сил X и Y; "
      "для шарнира двух стержней отделяемая ветвь выбирается автоматически.")));
    primaryLayout->addWidget(new QLabel(tr("Удаление двухшарнирного стержня: одна пара осевых сил")));
    forceMemberCutTable_ = new QTableWidget;
    forceMemberCutTable_->setColumnCount(3);
    forceMemberCutTable_->setHorizontalHeaderLabels({tr("Стержень"), tr("Концевые узлы"),
      tr("Осевой разрез (два шарнира)")});
    forceMemberCutTable_->horizontalHeader()->setSectionResizeMode(QHeaderView::Stretch);
    forceMemberCutTable_->setMaximumHeight(140);
    primaryLayout->addWidget(forceMemberCutTable_);
    primaryLayout->addWidget(new QLabel(tr("Полный разрез стержня в сечении: две пары сил и пара моментов")));
    forceSectionCutTable_ = new QTableWidget;
    forceSectionCutTable_->setColumnCount(4);
    forceSectionCutTable_->setHorizontalHeaderLabels({tr("Обычный стержень"), tr("Концевые узлы"),
      tr("Полный разрез: X, Y, M"), tr("Положение ξ от начала")});
    forceSectionCutTable_->horizontalHeader()->setSectionResizeMode(QHeaderView::Stretch);
    forceSectionCutTable_->setMaximumHeight(170);
    primaryLayout->addWidget(forceSectionCutTable_);
    auto *cutControls = new QHBoxLayout;
    auto *addHingeCut = new QPushButton(tr("Добавить разрез выбранного шарнира"));
    auto *removeHingeCut = new QPushButton(tr("Убрать выбранный разрез"));
    cutControls->addWidget(addHingeCut);
    cutControls->addWidget(removeHingeCut);
    cutControls->addStretch();
    primaryLayout->addLayout(cutControls);
    connect(addHingeCut, &QPushButton::clicked, this, [this] {
      const int source = forceHingeTable_->currentRow();
      if (source < 0 || source >= forceHingeTable_->rowCount()) return;
      auto *existing = qobject_cast<QCheckBox *>(forceHingeTable_->cellWidget(source, 2));
      if (existing && !existing->isChecked()) {
        existing->setChecked(true);
        return;
      }
      const QStringList incident = cell(forceHingeTable_, source, 1)
        .split(QLatin1Char(','), Qt::SkipEmptyParts);
      if (incident.size() == 2) return;
      QString branchName;
      for (const QString &raw : incident) {
        const QString candidate = raw.trimmed();
        bool used = false;
        for (int index = 0; index < forceHingeTable_->rowCount(); ++index) {
          auto *branch = qobject_cast<QLineEdit *>(forceHingeTable_->cellWidget(index, 3));
          auto *checked = qobject_cast<QCheckBox *>(forceHingeTable_->cellWidget(index, 2));
          if (cell(forceHingeTable_, index, 0) == cell(forceHingeTable_, source, 0)
              && checked && checked->isChecked() && branch
              && branch->text().trimmed() == candidate) used = true;
        }
        if (!used) { branchName = candidate; break; }
      }
      if (branchName.isEmpty() && !incident.isEmpty()) branchName = incident.first().trimmed();
      const int row = forceHingeTable_->rowCount();
      forceHingeTable_->insertRow(row);
      for (int col : {0, 1}) {
        put(forceHingeTable_, row, col, cell(forceHingeTable_, source, col));
        forceHingeTable_->item(row, col)->setFlags(Qt::ItemIsEnabled | Qt::ItemIsSelectable);
      }
      auto *enabled = new QCheckBox(tr("Разрезать"));
      enabled->setChecked(true);
      forceHingeTable_->setCellWidget(row, 2, enabled);
      auto *branch = new QLineEdit(branchName);
      branch->setPlaceholderText(tr("Например: AB, BC"));
      forceHingeTable_->setCellWidget(row, 3, branch);
      forceHingeTable_->setCurrentCell(row, 3);
      connect(enabled, &QCheckBox::toggled, this, [this, enabled] {
        for (int index = 0; index < forceHingeTable_->rowCount(); ++index)
          if (forceHingeTable_->cellWidget(index, 2) == enabled)
            forceHingeTable_->setCurrentCell(index, 2);
        forceMethodSolved_ = false; refreshForceMethodViews();
      });
      connect(branch, &QLineEdit::textChanged, this, [this] {
        forceMethodSolved_ = false; refreshForceMethodViews();
      });
      forceMethodSolved_ = false;
      refreshForceMethodViews();
    });
    connect(removeHingeCut, &QPushButton::clicked, this, [this] {
      const int row = forceHingeTable_->currentRow();
      if (row < 0) return;
      const QString id = cell(forceHingeTable_, row, 0);
      int rowsForHinge = 0;
      for (int index = 0; index < forceHingeTable_->rowCount(); ++index)
        if (cell(forceHingeTable_, index, 0) == id) ++rowsForHinge;
      if (rowsForHinge > 1) forceHingeTable_->removeRow(row);
      else if (auto *enabled = qobject_cast<QCheckBox *>(forceHingeTable_->cellWidget(row, 2)))
        enabled->setChecked(false);
      forceMethodSolved_ = false;
      refreshForceMethodViews();
    });
    views_[10]->setMinimumHeight(460);
    primaryLayout->addWidget(views_[10], 1);
    auto *primaryScroll = new QScrollArea;
    primaryScroll->setWidgetResizable(true);
    primaryScroll->setFrameShape(QFrame::NoFrame);
    primaryScroll->setWidget(primaryPage);
    forceMethodTabs_->addTab(primaryScroll, tr("Основная система"));

    auto diagramPage = [this](FrameView *view, QComboBox **selector,
                              const QString &label) {
      auto *page = new QWidget;
      auto *column = new QVBoxLayout(page);
      auto *row = new QHBoxLayout;
      row->addWidget(new QLabel(label));
      *selector = choice({tr("Изгибающий момент M"), tr("Продольная сила N"),
                          tr("Поперечная сила Q")});
      row->addWidget(*selector);
      row->addStretch();
      column->addLayout(row);
      column->addWidget(view, 1);
      connect(*selector, &QComboBox::currentIndexChanged, this,
              [this] { refreshForceMethodViews(); });
      return page;
    };
    forceLoadPage_ = diagramPage(views_[11], &forceLoadDiagramChoice_,
      tr("Грузовая эпюра основной системы:"));
    forceMethodTabs_->addTab(forceLoadPage_, tr("Грузовая эпюра"));
    auto *unitPage = new QWidget;
    auto *unitLayout = new QVBoxLayout(unitPage);
    auto *unitControls = new QHBoxLayout;
    unitControls->addWidget(new QLabel(tr("Единичная заменяющая сила:")));
    forceUnitChoice_ = new QComboBox;
    unitControls->addWidget(forceUnitChoice_, 1);
    unitControls->addWidget(new QLabel(tr("Эпюра:")));
    forceDiagramChoice_ = choice({tr("Изгибающий момент M"), tr("Продольная сила N"),
                                  tr("Поперечная сила Q")});
    unitControls->addWidget(forceDiagramChoice_);
    unitLayout->addLayout(unitControls);
    auto *unitSplit = new QSplitter(Qt::Vertical);
    unitSplit->setChildrenCollapsible(false);
    auto *schemePane = new QWidget;
    auto *schemeLayout = new QVBoxLayout(schemePane);
    schemeLayout->setContentsMargins(0, 0, 0, 0);
    schemeLayout->addWidget(new QLabel(tr("Единичная система и её опорные реакции")));
    forceUnitSchemeView_ = new FrameView;
    schemeLayout->addWidget(forceUnitSchemeView_, 1);
    auto *diagramPane = new QWidget;
    auto *diagramLayout = new QVBoxLayout(diagramPane);
    diagramLayout->setContentsMargins(0, 0, 0, 0);
    diagramLayout->addWidget(new QLabel(tr("Эпюра выбранной единичной системы")));
    diagramLayout->addWidget(views_[12], 1);
    unitSplit->addWidget(schemePane);
    unitSplit->addWidget(diagramPane);
    unitSplit->setStretchFactor(0, 1);
    unitSplit->setStretchFactor(1, 1);
    unitLayout->addWidget(unitSplit, 1);
    connect(forceUnitChoice_, &QComboBox::currentIndexChanged, this,
            [this] { refreshForceMethodViews(); });
    connect(forceDiagramChoice_, &QComboBox::currentIndexChanged, this,
            [this] { refreshForceMethodViews(); });
    forceMethodTabs_->addTab(unitPage, tr("Эпюры от единичных заменяющих сил"));
    auto *equationsPage = new QWidget;
    auto *equationsLayout = new QVBoxLayout(equationsPage);
    equationsLayout->addWidget(new QLabel(tr("Система канонических уравнений")));
    forceEquationSystem_ = new QTextEdit;
    forceEquationSystem_->setReadOnly(true);
    forceEquationSystem_->setLineWrapMode(QTextEdit::NoWrap);
    forceEquationSystem_->setFont(QFontDatabase::systemFont(QFontDatabase::FixedFont));
    forceEquationSystem_->setMinimumHeight(120);
    forceEquationSystem_->setMaximumHeight(260);
    equationsLayout->addWidget(forceEquationSystem_);
    equationsLayout->addWidget(new QLabel(tr("Основные неизвестные Xᵢ")));
    forceUnknowns_ = new QTextEdit;
    forceUnknowns_->setReadOnly(true);
    forceUnknowns_->setLineWrapMode(QTextEdit::NoWrap);
    forceUnknowns_->setFont(QFontDatabase::systemFont(QFontDatabase::FixedFont));
    forceUnknowns_->setMaximumHeight(150);
    equationsLayout->addWidget(forceUnknowns_);
    equationsLayout->addWidget(new QLabel(tr("Жёсткости, подстановка и найденные усилия")));
    forceEquations_ = new QTextEdit;
    forceEquations_->setReadOnly(true);
    equationsLayout->addWidget(forceEquations_, 1);
    forceMethodTabs_->addTab(equationsPage, tr("Канонические уравнения"));
    forceProducts_ = new QTextEdit;
    forceProducts_->setReadOnly(true);
    forceMethodTabs_->addTab(forceProducts_, tr("Перемножение эпюр"));
    forceThermalDetails_ = new QTextEdit;
    forceThermalDetails_->setReadOnly(true);
    forceMethodTabs_->addTab(forceThermalDetails_, tr("Температурный вклад"));
    forceKinematicDetails_ = new QTextEdit;
    forceKinematicDetails_->setReadOnly(true);
    forceMethodTabs_->addTab(forceKinematicDetails_, tr("Смещения опор"));
    forceMethodTabs_->setTabVisible(forceMethodTabs_->indexOf(forceThermalDetails_), false);
    forceMethodTabs_->setTabVisible(forceMethodTabs_->indexOf(forceKinematicDetails_), false);
    forceContributionPage_ = new QWidget;
    auto *contributionLayout = new QVBoxLayout(forceContributionPage_);
    auto *contributionControls = new QHBoxLayout;
    contributionControls->addWidget(new QLabel(tr("Заменяющая сила:")));
    forceContributionUnitChoice_ = new QComboBox;
    contributionControls->addWidget(forceContributionUnitChoice_, 1);
    contributionControls->addWidget(new QLabel(tr("Часть Xᵢ:")));
    forceContributionComponentChoice_ = new QComboBox;
    contributionControls->addWidget(forceContributionComponentChoice_, 1);
    contributionLayout->addLayout(contributionControls);
    forceContributionLabel_ = new QLabel;
    forceContributionLabel_->setWordWrap(true);
    contributionLayout->addWidget(forceContributionLabel_);
    forceContributionView_ = new FrameView;
    forceContributionView_->setDiagramOnly(true);
    forceContributionView_->setUseLocalAxesForDiagram(true);
    contributionLayout->addWidget(forceContributionView_, 1);
    connect(forceContributionUnitChoice_, &QComboBox::currentIndexChanged, this,
            [this] { refreshForceMethodViews(); });
    connect(forceContributionComponentChoice_, &QComboBox::currentIndexChanged, this,
            [this] { refreshForceMethodViews(); });
    forceMethodTabs_->addTab(forceContributionPage_, tr("MᵢXᵢ"));
    forceSumPage_ = new QWidget;
    auto *sumLayout = new QVBoxLayout(forceSumPage_);
    auto *sumControls = new QHBoxLayout;
    sumControls->addWidget(new QLabel(tr("Вклад:")));
    forceSumComponentChoice_ = new QComboBox;
    sumControls->addWidget(forceSumComponentChoice_, 1);
    sumControls->addWidget(new QLabel(tr("Этап сложения:")));
    forceSumStepChoice_ = new QComboBox;
    sumControls->addWidget(forceSumStepChoice_, 1);
    sumLayout->addLayout(sumControls);
    forceSumView_ = new FrameView;
    forceSumView_->setDiagramOnly(true);
    forceSumView_->setUseLocalAxesForDiagram(true);
    sumLayout->addWidget(forceSumView_, 1);
    auto *sectionControls = new QHBoxLayout;
    sectionControls->addWidget(new QLabel(tr("Стержень:")));
    forceSumRodChoice_ = new QComboBox;
    sectionControls->addWidget(forceSumRodChoice_, 1);
    sectionControls->addWidget(new QLabel(tr("ξ от начального узла:")));
    forceSumPosition_ = number(0.0, 3);
    forceSumPosition_->setRange(0.0, 1.0);
    forceSumPosition_->setSingleStep(0.05);
    sectionControls->addWidget(forceSumPosition_);
    sectionControls->addWidget(new QLabel(tr("Сторона:")));
    forceSumSideChoice_ = choice({tr("Слева"), tr("Справа")});
    sectionControls->addWidget(forceSumSideChoice_);
    sumLayout->addLayout(sectionControls);
    forceSumTable_ = new QTableWidget;
    forceSumTable_->setColumnCount(5);
    forceSumTable_->setHorizontalHeaderLabels({tr("Слагаемое"), tr("Ордината Mᵢ"),
      tr("Xᵢ"), tr("Вклад"), tr("Накопленная сумма")});
    forceSumTable_->horizontalHeader()->setSectionResizeMode(QHeaderView::Stretch);
    forceSumTable_->verticalHeader()->hide();
    forceSumTable_->setEditTriggers(QAbstractItemView::NoEditTriggers);
    forceSumTable_->setMaximumHeight(230);
    sumLayout->addWidget(forceSumTable_);
    connect(forceSumStepChoice_, &QComboBox::currentIndexChanged, this,
            [this] { refreshForceMethodViews(); });
    connect(forceSumComponentChoice_, &QComboBox::currentIndexChanged, this,
            [this] { refreshForceMethodViews(); });
    connect(forceSumRodChoice_, &QComboBox::currentIndexChanged, this,
            [this] { refreshForceMethodSumTable(); });
    connect(forceSumPosition_, &QDoubleSpinBox::valueChanged, this,
            [this] { refreshForceMethodSumTable(); });
    connect(forceSumSideChoice_, &QComboBox::currentIndexChanged, this,
            [this] { refreshForceMethodSumTable(); });
    forceMethodTabs_->addTab(forceSumPage_, tr("Сложение эпюр M"));
    auto *finalPage = diagramPage(views_[13], &forceFinalDiagramChoice_, tr("Итоговая эпюра:"));
    forceFinalComponentChoice_ = new QComboBox;
    forceFinalComponentChoice_->addItem(tr("Численный вклад"), 2);
    qobject_cast<QVBoxLayout *>(finalPage->layout())->insertWidget(1, forceFinalComponentChoice_);
    connect(forceFinalComponentChoice_, &QComboBox::currentIndexChanged, this,
            [this] { refreshForceMethodViews(); });
    forceMethodTabs_->addTab(finalPage, tr("Итоговые эпюры"));
    forceChecks_ = new QTextEdit;
    forceChecks_->setReadOnly(true);
    forceMethodTabs_->addTab(forceChecks_, tr("Проверки"));
    layout->addWidget(forceMethodTabs_, 1);
    tabs_->addTab(page, tr("Метод сил"));
  }
  for (auto *view : views_) {
    connect(view, &FrameView::objectSelected, this, [this](bool rod, int index) {
      selectObject(rod, index);
    });
  }
  connect(tabs_, &QTabWidget::currentChanged, this, [this] { refreshResults(); });

  projectDock_ = new QDockWidget(tr("Дерево проекта"), this);
  projectDock_->setObjectName("projectDock");
  tree_ = new QTreeWidget;
  tree_->setHeaderHidden(true);
  projectDock_->setWidget(tree_);
  addDockWidget(Qt::LeftDockWidgetArea, projectDock_);
  connect(tree_, &QTreeWidget::itemClicked, this, [this](QTreeWidgetItem *item) {
    if (item->data(0, Qt::UserRole).isValid())
      selectObject(item->data(0, Qt::UserRole).toBool(),
                   item->data(0, Qt::UserRole+1).toInt());
  });
  propertiesDock_ = new QDockWidget(tr("Свойства"), this);
  propertiesDock_->setObjectName("propertiesDock");
  auto *propertiesScroll = new QScrollArea;
  propertiesScroll->setWidgetResizable(true);
  inspector_ = new QWidget;
  inspectorForm_ = new QFormLayout(inspector_);
  propertiesScroll->setWidget(inspector_);
  propertiesDock_->setWidget(propertiesScroll);
  addDockWidget(Qt::RightDockWidgetArea, propertiesDock_);
  resultsDock_ = new QDockWidget(tr("Расчёт и сообщения"), this);
  resultsDock_->setObjectName("resultsDock");
  resultText_ = new QTextEdit;
  resultText_->setReadOnly(true);
  resultText_->setLineWrapMode(QTextEdit::NoWrap);
  resultsDock_->setWidget(resultText_);
  addDockWidget(Qt::BottomDockWidgetArea, resultsDock_);
  for (auto *dock : {projectDock_, propertiesDock_, resultsDock_})
    viewMenu->addAction(dock->toggleViewAction());
  resizeDocks({projectDock_, propertiesDock_}, {230, 300}, Qt::Horizontal);
  resizeDocks({resultsDock_}, {200}, Qt::Vertical);
  statusBar()->showMessage(tr("Готово"));
}

QVector<QPointF> MainWindow::points() const {
  QVector<QPointF> out;
  for (const auto &p : mohr::document_nodes(*document_)) out.append(QPointF(p.x, p.y));
  return out;
}
QStringList MainWindow::pointNames() const {
  QStringList out;
  for (const auto &p : mohr::document_nodes(*document_)) out << qs(p.id);
  return out;
}
QVector<QPair<int, int>> MainWindow::edges() const {
  QVector<QPair<int, int>> out;
  for (const auto &r : mohr::document_rods(*document_))
    out.append({static_cast<int>(r.start), static_cast<int>(r.end)});
  return out;
}
QStringList MainWindow::edgeNames() const {
  QStringList out;
  for (const auto &r : mohr::document_rods(*document_)) out << qs(r.id);
  return out;
}
void MainWindow::refresh() {
  const auto rods = mohr::document_rods(*document_);
  {
    const QSignalBlocker blocked(axisRodChoice_);
    const int current = axisRodChoice_->currentIndex();
    axisRodChoice_->clear();
    for (const auto &rod : rods) axisRodChoice_->addItem(qs(rod.id));
    const int next = axisRodChoice_->count() == 0 ? -1 :
      selectedRod_ && selectedIndex_ >= 0 ? selectedIndex_ :
      std::clamp(current, 0, axisRodChoice_->count() - 1);
    axisRodChoice_->setCurrentIndex(next);
  }
  tree_->clear();
  auto *pointsRoot = new QTreeWidgetItem(tree_, {tr("Точки")});
  for (const auto &node : mohr::document_nodes(*document_)) {
    auto *item = new QTreeWidgetItem(pointsRoot, {qs(node.id)});
    item->setData(0, Qt::UserRole, false);
    item->setData(0, Qt::UserRole+1, static_cast<int>(node.index));
  }
  auto *rodsRoot = new QTreeWidgetItem(tree_, {tr("Стержни")});
  for (const auto &rod : rods) {
    auto *item = new QTreeWidgetItem(rodsRoot, {qs(rod.id)});
    item->setData(0, Qt::UserRole, true);
    item->setData(0, Qt::UserRole+1, static_cast<int>(rod.index));
  }
  tree_->expandAll();
  refreshForceMethodChoices();
  refreshCalculationUi();
  refreshAxisDescription();
  refreshScene(); refreshInspector(); refreshResults(); updateTitle();
}
void MainWindow::refreshForceMethodChoices() {
  const quint64 revision = mohr::document_revision(*document_);
  if (forceChoiceRevision_ == revision) return;
  forceMethodSolved_ = false;
  QHash<QString, int> previousSupports;
  QHash<QString, double> previousNormals;
  QHash<QString, QStringList> previousCuts;
  QSet<QString> previousMemberCuts;
  QHash<QString, double> previousSectionCuts;
  const bool restoring = forceChoiceRevision_ == std::numeric_limits<quint64>::max();
  for (int row = 0; row < forceSupportTable_->rowCount(); ++row) {
    const QString id = cell(forceSupportTable_, row, 0);
    auto *support = qobject_cast<QComboBox *>(forceSupportTable_->cellWidget(row, 2));
    auto *normal = qobject_cast<QDoubleSpinBox *>(forceSupportTable_->cellWidget(row, 3));
    if (support) previousSupports.insert(id, support->currentData().toInt());
    if (normal) previousNormals.insert(id, normal->value());
  }
  for (int row = 0; row < forceHingeTable_->rowCount(); ++row) {
    auto *enabled = qobject_cast<QCheckBox *>(forceHingeTable_->cellWidget(row, 2));
    auto *branch = qobject_cast<QLineEdit *>(forceHingeTable_->cellWidget(row, 3));
    if (enabled && enabled->isChecked() && branch)
      previousCuts[cell(forceHingeTable_, row, 0)].append(branch->text());
  }
  for (int row = 0; row < forceMemberCutTable_->rowCount(); ++row) {
    auto *cut = qobject_cast<QCheckBox *>(forceMemberCutTable_->cellWidget(row, 2));
    if (cut && cut->isChecked()) previousMemberCuts.insert(cell(forceMemberCutTable_, row, 0));
  }
  for (int row = 0; row < forceSectionCutTable_->rowCount(); ++row) {
    auto *cut = qobject_cast<QCheckBox *>(forceSectionCutTable_->cellWidget(row, 2));
    auto *position = qobject_cast<QDoubleSpinBox *>(forceSectionCutTable_->cellWidget(row, 3));
    if (cut && cut->isChecked() && position)
      previousSectionCuts.insert(cell(forceSectionCutTable_, row, 0), position->value());
  }
  const QStringList supportNames = {tr("Нет"), tr("Жёсткая заделка"),
    tr("Шарнирно неподвижная"), tr("Шарнирно подвижная"), tr("Скользящая заделка")};
  const auto nodes = mohr::document_nodes(*document_);
  const auto rods = mohr::document_rods(*document_);
  if (restoring) {
    const auto options = mohr::document_force_method_saved_options(*document_);
    for (const auto &[box, checked] : {
      std::pair{forceEducational_, options.educational_rounding},
      std::pair{forceSymmetry_, options.check_symmetry},
      std::pair{forceAxial_, options.include_axial},
      std::pair{forceForce_, options.include_force},
      std::pair{forceThermal_, options.include_thermal},
      std::pair{forceKinematic_, options.include_kinematic}}) {
      const QSignalBlocker blocked(box);
      box->setChecked(checked);
    }
    for (const auto &saved : mohr::document_force_method_saved_supports(*document_)) {
      if (saved.node_index >= nodes.size()) continue;
      const QString id = qs(nodes[saved.node_index].id);
      previousSupports.insert(id, saved.primary_support);
      previousNormals.insert(id, saved.normal_deg);
    }
    for (const auto &saved : mohr::document_force_method_saved_hinges(*document_)) {
      if (saved.node_index >= nodes.size()) continue;
      QStringList names;
      for (const auto index : saved.separated_rods)
        if (index < rods.size()) names << qs(rods[index].id);
      previousCuts[qs(nodes[saved.node_index].id)].append(names.join(", "));
    }
    for (const auto index : mohr::document_force_method_saved_member_cuts(*document_))
      if (index < rods.size()) previousMemberCuts.insert(qs(rods[index].id));
    for (const auto &saved : mohr::document_force_method_saved_section_cuts(*document_))
      if (saved.rod_index < rods.size())
        previousSectionCuts.insert(qs(rods[saved.rod_index].id), saved.position);
  }
  forceSupportTable_->setRowCount(0);
  forceHingeTable_->setRowCount(0);
  forceMemberCutTable_->setRowCount(0);
  forceSectionCutTable_->setRowCount(0);
  QSet<std::uint32_t> rodsWithPointLoads;
  for (const auto &load : mohr::document_point_loads(*document_))
    rodsWithPointLoads.insert(load.rod);
  for (const auto &rod : rods) {
    const int row = forceMemberCutTable_->rowCount();
    forceMemberCutTable_->insertRow(row);
    const QString id = qs(rod.id);
    put(forceMemberCutTable_, row, 0, id);
    put(forceMemberCutTable_, row, 1,
      qs(nodes[rod.start].id) + QString::fromUtf8("–") + qs(nodes[rod.end].id));
    for (int col : {0, 1})
      forceMemberCutTable_->item(row, col)->setFlags(Qt::ItemIsEnabled | Qt::ItemIsSelectable);
    auto *cut = new QCheckBox(tr("Разрезать"));
    const bool eligible = rod.hinge_start && rod.hinge_end
      && std::abs(rod.qx) <= 1e-12 && std::abs(rod.qy) <= 1e-12
      && !rodsWithPointLoads.contains(rod.index);
    cut->setEnabled(eligible);
    cut->setChecked(eligible && previousMemberCuts.contains(id));
    if (!eligible)
      cut->setToolTip(tr("Нужны шарниры на обоих концах и отсутствие силовых нагрузок на длине стержня."));
    forceMemberCutTable_->setCellWidget(row, 2, cut);
    connect(cut, &QCheckBox::toggled, this, [this] {
      forceMethodSolved_ = false; refreshForceMethodViews();
    });
    const int sectionRow = forceSectionCutTable_->rowCount();
    forceSectionCutTable_->insertRow(sectionRow);
    put(forceSectionCutTable_, sectionRow, 0, id);
    put(forceSectionCutTable_, sectionRow, 1,
      qs(nodes[rod.start].id) + QString::fromUtf8("–") + qs(nodes[rod.end].id));
    for (int col : {0, 1})
      forceSectionCutTable_->item(sectionRow, col)->setFlags(Qt::ItemIsEnabled | Qt::ItemIsSelectable);
    auto *sectionCut = new QCheckBox(tr("Разрезать"));
    sectionCut->setChecked(previousSectionCuts.contains(id));
    sectionCut->setToolTip(tr("Разрез в выбранном сечении заменяется парами сил X, Y и моментов M. Устойчивость основной системы проверяется при расчёте."));
    forceSectionCutTable_->setCellWidget(sectionRow, 2, sectionCut);
    auto *position = number(previousSectionCuts.value(id, 0.5), 6);
    position->setRange(0.000001, 0.999999);
    position->setSingleStep(0.01);
    position->setToolTip(tr("Доля длины от начального узла к конечному: 0 < ξ < 1"));
    forceSectionCutTable_->setCellWidget(sectionRow, 3, position);
    connect(sectionCut, &QCheckBox::toggled, this, [this] {
      forceMethodSolved_ = false; refreshForceMethodViews();
    });
    connect(position, &QDoubleSpinBox::valueChanged, this, [this] {
      forceMethodSolved_ = false; refreshForceMethodViews();
    });
  }
  for (const auto &node : nodes) {
    const QString id = qs(node.id);
    if (node.support != 0) {
      const int row = forceSupportTable_->rowCount();
      forceSupportTable_->insertRow(row);
      put(forceSupportTable_, row, 0, id);
      put(forceSupportTable_, row, 1, supportNames.value(node.support));
      for (int col : {0, 1})
        forceSupportTable_->item(row, col)->setFlags(Qt::ItemIsEnabled | Qt::ItemIsSelectable);
      auto *primary = new QComboBox;
      const QList<int> options = node.support == 1 ? QList<int>{1, 2, 3, 4, 0}
        : node.support == 2 ? QList<int>{2, 3, 0}
        : node.support == 4 ? QList<int>{4, 3, 0}
        : QList<int>{3, 0};
      for (int kind : options) primary->addItem(supportNames.value(kind), kind);
      const int prior = primary->findData(previousSupports.value(id, node.support));
      primary->setCurrentIndex(prior < 0 ? 0 : prior);
      forceSupportTable_->setCellWidget(row, 2, primary);
      auto *normal = number(previousNormals.value(id, node.normal_deg), 2);
      normal->setRange(-360.0, 360.0);
      forceSupportTable_->setCellWidget(row, 3, normal);
      connect(primary, &QComboBox::currentIndexChanged, this, [this] {
        forceMethodSolved_ = false; refreshForceMethodViews();
      });
      connect(normal, &QDoubleSpinBox::valueChanged, this, [this] {
        forceMethodSolved_ = false; refreshForceMethodViews();
      });
    }
    QStringList incident;
    bool hasRelease = false;
    for (const auto &rod : rods) {
      if (rod.start == node.index || rod.end == node.index) {
        incident << qs(rod.id);
        hasRelease = hasRelease || (rod.start == node.index && rod.hinge_start)
          || (rod.end == node.index && rod.hinge_end);
      }
    }
    if (hasRelease && incident.size() >= 2) {
      QStringList entries = previousCuts.value(id);
      if (entries.isEmpty()) entries << QString();
      for (const QString &entry : entries) {
        const int row = forceHingeTable_->rowCount();
        forceHingeTable_->insertRow(row);
        put(forceHingeTable_, row, 0, id);
        put(forceHingeTable_, row, 1, incident.join(", "));
        for (int col : {0, 1})
          forceHingeTable_->item(row, col)->setFlags(Qt::ItemIsEnabled | Qt::ItemIsSelectable);
        auto *enabled = new QCheckBox(tr("Разрезать"));
        enabled->setChecked(!entry.isEmpty());
        forceHingeTable_->setCellWidget(row, 2, enabled);
        auto *branch = new QLineEdit(entry.isEmpty() && incident.size() == 2
          ? incident.first() : entry);
        branch->setPlaceholderText(tr("Например: AB, BC"));
        forceHingeTable_->setCellWidget(row, 3, branch);
        connect(enabled, &QCheckBox::toggled, this, [this, enabled] {
          for (int index = 0; index < forceHingeTable_->rowCount(); ++index)
            if (forceHingeTable_->cellWidget(index, 2) == enabled)
              forceHingeTable_->setCurrentCell(index, 2);
          forceMethodSolved_ = false; refreshForceMethodViews();
        });
        connect(branch, &QLineEdit::textChanged, this, [this] {
          forceMethodSolved_ = false; refreshForceMethodViews();
        });
      }
    }
  }
  forceChoiceRevision_ = revision;
  forceDegree_->setText(qs(mohr::document_force_method_degree(*document_)));
}
void MainWindow::refreshCalculationUi() {
  const auto settings = mohr::document_settings(*document_);
  for (const auto &[box, checked] : {
    std::pair{unitX_, settings.unit_x}, std::pair{unitY_, settings.unit_y},
    std::pair{unitPhi_, settings.unit_phi}, std::pair{forceEffect_, settings.force},
    std::pair{thermalEffect_, settings.thermal},
    std::pair{kinematicEffect_, settings.kinematic}}) {
    const QSignalBlocker blocked(box);
    box->setChecked(checked);
  }
  QStringList directions, effects;
  if (settings.unit_x) directions << "X";
  if (settings.unit_y) directions << "Y";
  if (settings.unit_phi) directions << "φ";
  if (settings.force) effects << tr("силовое");
  if (settings.thermal) effects << tr("температурное");
  if (settings.kinematic) effects << tr("кинематическое");
  calcSummary_->setText(tr("Направления: %1 · воздействия: %2")
    .arg(directions.isEmpty() ? tr("только грузовая система") : directions.join(", "),
         effects.isEmpty() ? tr("не выбраны") : effects.join(", ")));

  const auto nodes = mohr::document_nodes(*document_);
  const auto rods = mohr::document_rods(*document_);
  const auto motions = mohr::document_motions(*document_);
  const bool hasForce = std::any_of(nodes.begin(), nodes.end(), [](const auto &node) {
      return node.fx != 0 || node.fy != 0 || node.mz != 0;
    }) || std::any_of(rods.begin(), rods.end(), [](const auto &rod) {
      return rod.qx != 0 || rod.qy != 0;
    }) || !mohr::document_point_loads(*document_).empty();
  const bool hasTemperature = std::any_of(rods.begin(), rods.end(), [](const auto &rod) {
    return rod.has_temperature;
  });
  const bool hasMotion = std::any_of(motions.begin(), motions.end(), [](const auto &motion) {
    return std::abs(motion.displacement) > 1e-12;
  });
  if (!femSolved_ && tabs_->currentIndex() < 4) tabs_->setCurrentIndex(4);
  tabs_->setTabVisible(0, femSolved_);
  tabs_->setTabVisible(1, femSolved_ && settings.force && hasForce);
  tabs_->setTabVisible(2, femSolved_ && settings.thermal && hasTemperature);
  tabs_->setTabVisible(3, femSolved_ && settings.kinematic && hasMotion);
  femSceneTabs_->setTabVisible(2, femSolved_);
  femSceneTabs_->setTabText(0, femSolved_ ? tr("Схема и реакции") : tr("Расчётная схема"));
  if (!femSolved_ && femSceneTabs_->currentIndex() == 2) femSceneTabs_->setCurrentIndex(0);
  femResultControls_->setVisible(femSolved_);
  exportButton_->setVisible(femSolved_);
  exportWordAction_->setEnabled(femSolved_);
  floorAction_->setEnabled(femSolved_);
  if (femSolved_) {
    calcOptions_->hide();
    calcOptionsButton_->setText(tr("Состав расчёта ▾"));
  }
  {
    const QSignalBlocker blocked(femCaseChoice_);
    femCaseChoice_->clear();
    femCaseChoice_->addItem(tr("Грузовая"), 0);
    if (settings.unit_x) femCaseChoice_->addItem(tr("Единичная сила X"), 1);
    if (settings.unit_y) femCaseChoice_->addItem(tr("Единичная сила Y"), 2);
    if (settings.unit_phi) femCaseChoice_->addItem(tr("Единичный момент φ"), 3);
    const int selected = femCaseChoice_->findData(femCase_);
    if (selected < 0) femCase_ = 0;
    femCaseChoice_->setCurrentIndex(std::max(0, femCaseChoice_->findData(femCase_)));
  }
}
void MainWindow::refreshAxisDescription() {
  const auto rods = mohr::document_rods(*document_);
  const bool byEndpoints = mohr::document_settings(*document_).local_axis_mode == 0;
  if (axisRodChoice_->currentIndex() >= 0 && axisRodChoice_->currentIndex() < static_cast<int>(rods.size())) {
    const auto &rod = rods[axisRodChoice_->currentIndex()];
    const auto names = pointNames();
    const auto from = rod.local_axis_from_end ? rod.end : rod.start;
    const auto to = rod.local_axis_from_end ? rod.start : rod.end;
    axisDescription_->setText(tr("Местная X: %1 → %2; местная Y — поворот X против часовой стрелки. %3")
      .arg(names.value(from), names.value(to),
           rod.local_axis_inverted ? tr("Направление инвертировано вручную.")
                                   : byEndpoints ? tr("От начала стержня к концу.")
                                                 : tr("Автоматически вправо/вверх.")));
  } else {
    axisDescription_->setText(tr("Добавьте стержень, чтобы задать местные оси."));
  }
}
void MainWindow::refreshScene() {
  QElapsedTimer timer;
  timer.start();
  const auto pts = points();
  const auto names = pointNames();
  const auto rods = edges();
  const auto rodNames = edgeNames();
  QVector<mohr::CurvePointDto> manualCurves[3], femCurve, floorCurve;
  for (int i = 0; i < 3; ++i)
    if (manualFields_[i] >= 0)
      for (const auto &point : mohr::document_manual_curve(*document_, manualFields_[i]))
        manualCurves[i].append(point);
  if (femSolved_)
    for (const auto &point : mohr::document_fem_curve(*document_, femCase_, femField_))
      femCurve.append(point);
  for (const auto &point : mohr::document_floor_curve(*document_, floorField_))
    floorCurve.append(point);
  QVector<mohr::NodeDto> loadedNodes;
  QVector<mohr::RodDto> loadedRods;
  for (const auto &n : mohr::document_nodes(*document_)) loadedNodes.append(n);
  for (const auto &r : mohr::document_rods(*document_)) loadedRods.append(r);
  QVector<bool> hingeNodes(pts.size(), false);
  for (const auto &rod : loadedRods) {
    if (rod.hinge_start && static_cast<int>(rod.start) < hingeNodes.size())
      hingeNodes[rod.start] = true;
    if (rod.hinge_end && static_cast<int>(rod.end) < hingeNodes.size())
      hingeNodes[rod.end] = true;
  }
  QVector<bool> localAxes;
  for (const auto &r : loadedRods) localAxes.append(r.local_axis_from_end);
  QVector<mohr::PointLoadDto> pointLoads;
  for (const auto &load : mohr::document_point_loads(*document_)) pointLoads.append(load);
  QVector<mohr::MotionDto> motions;
  for (const auto &motion : mohr::document_motions(*document_)) motions.append(motion);
  QVector<mohr::ReactionDto> reactions;
  if (femSolved_) for (const auto &r : mohr::document_reactions(*document_, femCase_)) reactions.append(r);
  QVector<mohr::ReactionDto> actualReactions;
  if (femSolved_)
    for (const auto &r : mohr::document_reactions(*document_, 0)) actualReactions.append(r);
  auto caseNodes = loadedNodes;
  auto caseRods = loadedRods;
  if (femCase_ != 0) {
    for (auto &node : caseNodes) node.fx = node.fy = node.mz = 0.0;
    for (auto &rod : caseRods) rod.qx = rod.qy = 0.0;
    const int target = static_cast<int>(mohr::document_target_node(*document_));
    if (target >= 0 && target < caseNodes.size()) {
      if (femCase_ == 1) caseNodes[target].fx = 1.0;
      if (femCase_ == 2) caseNodes[target].fy = 1.0;
      if (femCase_ == 3) caseNodes[target].mz = 1.0;
    }
  }
  lastPrepareMs_ = timer.nsecsElapsed() / 1.0e6;
  timer.restart();
  for (auto *view : views_) view->beginUpdate();
  for (auto *view : views_) {
    view->setModel(pts, names, rods, rodNames);
    view->setHingeNodes(hingeNodes);
    view->setLocalAxisDirections(localAxes);
  }
  QVector<bool> floorAxes;
  for (const auto &rod : loadedRods)
    floorAxes.append(loadedNodes[rod.start].x > loadedNodes[rod.end].x);
  views_[8]->setLocalAxisDirections(floorAxes);
  const QVector<mohr::CurvePointDto> noCurve;
  const QStringList manualDiagramNames = {
    "M", "N", "Q", "mₓ", "mᵧ", "mφ", "nₓ", "nᵧ", "nφ"};
  const QStringList femDiagramNames = {"M", "N", "Q"};
  for (int i = 0; i < 14; ++i) {
    const auto &curve = i == 4 ? femCurve : i == 5 ? manualCurves[0]
      : i == 8 ? floorCurve : i == 1 || i == 2 ? manualCurves[i] : noCurve;
    const int manualField = i == 5 ? manualFields_[0]
      : i == 1 || i == 2 ? manualFields_[i] : -1;
    views_[i]->setDiagramPositiveAlongLocalY(
      i == 8 ? floorField_ == 1
      : i == 4 ? femField_ == 1 || femField_ == 2
             : manualField == 1 || manualField == 2 || manualField >= 6);
    const QString diagramName = i == 8 ? (floorField_ == 0 ? "M" : "Q")
      : i == 4 ? femDiagramNames.value(femField_)
                                       : manualDiagramNames.value(manualField);
    views_[i]->setDiagram(curve, diagramName,
                          colors_.diagrams, i == 3 ? 5 : displayDecimals_);
    views_[i]->setDiagramValueProvider([this, i](int rod, double t) {
      try {
        if (i == 4 && femSolved_)
          return mohr::document_fem_ordinate(*document_, femCase_, femField_, rod, t);
        if (i == 8)
          return mohr::document_floor_ordinate(*document_, floorField_, rod, t);
        const int field = i == 5 ? manualFields_[0]
          : i == 1 || i == 2 ? manualFields_[i] : -1;
        if (field >= 0)
          return mohr::document_manual_ordinate(*document_, field, rod, t);
      } catch (const std::exception &) {
        // Если схема сменилась во время наведения, показываем значение нарисованной линии.
      }
      return std::numeric_limits<double>::quiet_NaN();
    });
    views_[i]->setShowValues(showValues_);
  }
  views_[0]->setLoads(loadedNodes, loadedRods);
  views_[0]->setTemperatures(showTemperatures_ ? loadedRods : QVector<mohr::RodDto>());
  views_[0]->setPointLoads(pointLoads);
  views_[0]->setReactions(actualReactions, reactionActual_, displayDecimals_);
  views_[5]->setLoads(loadedNodes, loadedRods);
  views_[4]->setLoads(loadedNodes, loadedRods);
  views_[6]->setLoads(caseNodes, caseRods);
  views_[6]->setTemperatures(showTemperatures_ && femCase_ == 0
    ? loadedRods : QVector<mohr::RodDto>());
  views_[2]->setTemperatures(loadedRods);
  auto supportNodes = loadedNodes;
  auto supportRods = loadedRods;
  for (auto &node : supportNodes) node.fx = node.fy = node.mz = 0.0;
  for (auto &rod : supportRods) rod.qx = rod.qy = 0.0;
  views_[3]->setLoads(supportNodes, supportRods);
  views_[3]->setMotions(motions);
  views_[6]->setPointLoads(femCase_ == 0 ? pointLoads : QVector<mohr::PointLoadDto>());
  views_[6]->setReactions(reactions, reactionActual_, displayDecimals_);
  QVector<mohr::FloorSegmentDto> floorSegments;
  QVector<mohr::FloorHingeDto> floorHinges;
  QVector<mohr::ReactionDto> floorReactions;
  for (const auto &part : mohr::document_floor_segments(*document_)) floorSegments.append(part);
  for (const auto &hinge : mohr::document_floor_hinges(*document_)) floorHinges.append(hinge);
  for (const auto &reaction : mohr::document_floor_reactions(*document_)) floorReactions.append(reaction);
  floorSchemeView_->setScheme(loadedNodes, loadedRods, pointLoads, floorSegments, floorHinges,
                              floorReactions, floorFromRight_, floorPinOnRight_,
                              reactionActual_, displayDecimals_, colors_.canvas, colors_.frame,
                              colors_.supports, colors_.loads, colors_.reactions);
  for (auto *view : views_) view->endUpdate();
  refreshForceMethodViews();
  lastSceneMs_ = timer.nsecsElapsed() / 1.0e6;
}
void MainWindow::refreshResults() {
  const int tab = tabs_->currentIndex();
  if (tab == 5) {
    resultText_->setPlainText(forceMethodSolved_
      ? qs(mohr::document_force_method_details(*document_, 0))
      : forceDegree_->text() + "\n" + tr("Выберите основную систему и выполните расчёт."));
    return;
  }
  if (tab == 4) {
    resultText_->setPlainText(qs(mohr::document_fem_details(*document_)));
    return;
  }
  if (tab == 0 && manualSceneTabs_->currentIndex() == 2) {
    resultText_->setPlainText(qs(mohr::document_floor_details(*document_, floorFromRight_)));
    return;
  }
  const auto settings = mohr::document_settings(*document_);
  try {
    const auto lines = mohr::document_results(*document_);
    QString text;
    const int effect = tab == 2 ? 1 : tab == 3 ? 2 : 0;
    const QStringList components = {tr("Горизонтальное"), tr("Вертикальное"), tr("Поворот")};
    for (const auto &line : lines) {
      if (line.effect != effect) continue;
      text += components.value(line.component) + ": " + qs(line.value) + "\n";
      if (!qs(line.details).isEmpty()) text += qs(line.details) + "\n";
      text += "\n";
    }
    text += tr("В итоговый отчёт включены: %1%2%3")
      .arg(settings.force ? tr("силовое ") : QString())
      .arg(settings.thermal ? tr("температурное ") : QString())
      .arg(settings.kinematic ? tr("кинематическое") : QString());
    resultText_->setPlainText(text);
  } catch (const std::exception &e) {
    resultText_->setPlainText(QString::fromUtf8(e.what()));
  }
}
void MainWindow::selectObject(bool rod, int index) {
  selectedRod_ = rod; selectedIndex_ = index;
  if (rod && axisRodChoice_ && index >= 0) {
    const QSignalBlocker blocked(axisRodChoice_);
    axisRodChoice_->setCurrentIndex(index);
  }
  refreshAxisDescription();
  refreshInspector();
}
void MainWindow::refreshInspector() {
  while (inspectorForm_->rowCount()) inspectorForm_->removeRow(0);
  if (selectedIndex_ < 0) {
    inspectorForm_->addRow(new QLabel(tr("Выберите точку или стержень на схеме либо в дереве.")));
    return;
  }
  try {
    if (!selectedRod_) {
      const auto nodes = mohr::document_nodes(*document_);
      if (selectedIndex_ >= static_cast<int>(nodes.size())) { selectedIndex_ = -1; return; }
      const auto &node = nodes[selectedIndex_];
      auto *id = new QLineEdit(qs(node.id));
      auto *x = number(node.x), *y = number(node.y);
      auto *support = choice({tr("Нет"), tr("Заделка"), tr("Шарнирно неподвижная"),
                              tr("Шарнирно подвижная"), tr("Ползун")}, node.support);
      auto *normal = number(node.normal_deg, 2);
      normal->setToolTip(tr("Нормаль к направлению свободного перемещения: 0° — вправо, 90° — вверх."));
      normal->setEnabled(node.support == 3 || node.support == 4);
      connect(support, &QComboBox::currentIndexChanged, normal, [normal](int kind) {
        normal->setEnabled(kind == 3 || kind == 4);
      });
      auto *fx = number(node.fx), *fy = number(node.fy), *mz = number(node.mz);
      inspectorForm_->addRow(tr("Точка"), id);
      inspectorForm_->addRow("X", x); inspectorForm_->addRow("Y", y);
      inspectorForm_->addRow(tr("Опора"), support);
      inspectorForm_->addRow(tr("Нормаль опоры, °"), normal);
      inspectorForm_->addRow("Fx", fx); inspectorForm_->addRow("Fy", fy);
      inspectorForm_->addRow("Mz", mz);
      auto *target = new QPushButton(tr("Искомая точка"));
      inspectorForm_->addRow(target);
      connect(target, &QPushButton::clicked, this, [this] {
        try { mohr::document_set_target(*document_, selectedIndex_); femSolved_ = false; refresh(); }
        catch (const std::exception &e) { showError(e.what()); }
      });
      auto *apply = new QPushButton(tr("Применить"));
      inspectorForm_->addRow(apply);
      connect(apply, &QPushButton::clicked, this, [this,id,x,y,support,normal,fx,fy,mz] {
        try {
          auto draft = mohr::clone_document(*document_);
          mohr::document_set_node(*draft, selectedIndex_, utf8(id->text()), x->value(), y->value());
          mohr::document_set_fem_node(*draft, selectedIndex_, support->currentIndex(),
                                      normal->value(), fx->value(), fy->value(), mz->value());
          document_ = std::move(draft);
          femSolved_ = false;
          refresh();
        } catch (const std::exception &e) { showError(e.what()); }
      });
      auto *remove = new QPushButton(tr("Удалить точку и связанные стержни"));
      inspectorForm_->addRow(remove);
      connect(remove, &QPushButton::clicked, this, [this] {
        if (QMessageBox::question(this, tr("Удалить точку"),
              tr("Удалить точку вместе с примыкающими стержнями?")) != QMessageBox::Yes) return;
        try {
          mohr::document_remove_node(*document_, selectedIndex_);
          selectedIndex_ = -1; femSolved_ = false; refresh();
        } catch (const std::exception &e) { showError(e.what()); }
      });
    } else {
      const auto rods = mohr::document_rods(*document_);
      if (selectedIndex_ >= static_cast<int>(rods.size())) { selectedIndex_ = -1; return; }
      const auto &rod = rods[selectedIndex_];
      auto *id = new QLineEdit(qs(rod.id));
      auto *from = choice(pointNames(), static_cast<int>(rod.start));
      auto *to = choice(pointNames(), static_cast<int>(rod.end));
      auto *h = number(rod.h);
      auto *eiPreset = choice({tr("По умолчанию")}), *alphaPreset = choice({tr("По умолчанию")});
      eiPreset->setItemData(0, -1); alphaPreset->setItemData(0, -1);
      for (const auto &p : mohr::document_properties(*document_, false)) {
        eiPreset->addItem(qs(p.name), static_cast<int>(p.id));
        if (static_cast<int>(p.id) == rod.ei_preset) eiPreset->setCurrentIndex(eiPreset->count()-1);
      }
      for (const auto &p : mohr::document_properties(*document_, true)) {
        alphaPreset->addItem(qs(p.name), static_cast<int>(p.id));
        if (static_cast<int>(p.id) == rod.alpha_preset) alphaPreset->setCurrentIndex(alphaPreset->count()-1);
      }
      auto *hs = new QCheckBox(tr("В начале")), *he = new QCheckBox(tr("В конце"));
      hs->setChecked(rod.hinge_start); he->setChecked(rod.hinge_end);
      auto *qx = number(rod.qx), *qy = number(rod.qy);
      auto *ea = number(rod.ea), *ei = number(rod.ei);
      const bool usesStiffnessSet = rod.stiffness_preset >= 0;
      QString stiffnessName;
      if (usesStiffnessSet) {
        for (const auto &preset : mohr::document_stiffness_presets(*document_)) {
          if (static_cast<int>(preset.id) == rod.stiffness_preset) {
            stiffnessName = qs(preset.name);
            break;
          }
        }
      }
      eiPreset->setToolTip(tr("Численный набор задаёт полное EI. Аналитический коэффициент умножает базовое EI стержня, если оно задано."));
      ei->setToolTip(tr("Базовое EI стержня для МКЭ и метода сил. Численный набор EI заменяет его, аналитический набор умножает на коэффициент."));
      auto *temp = new QCheckBox(tr("Температурное воздействие"));
      temp->setChecked(rod.has_temperature);
      auto *tu = number(rod.t_upper), *tl = number(rod.t_lower);
      inspectorForm_->addRow(tr("Стержень"), id);
      inspectorForm_->addRow(tr("Начало"), from); inspectorForm_->addRow(tr("Конец"), to);
      inspectorForm_->addRow("h", h);
      if (usesStiffnessSet) {
        auto *source = new QLabel(stiffnessName);
        source->setToolTip(tr("Изменить назначение можно через Редактирование → Назначение свойств стержням."));
        inspectorForm_->addRow(tr("Набор E, A, I"), source);
      }
      inspectorForm_->addRow(tr("Набор EI"), eiPreset); inspectorForm_->addRow("α", alphaPreset);
      inspectorForm_->addRow(tr("Шарнир"), hs); inspectorForm_->addRow(QString(), he);
      inspectorForm_->addRow("qx", qx); inspectorForm_->addRow("qy", qy);
      inspectorForm_->addRow(tr("EA численно, 0 = аналитически"), ea);
      inspectorForm_->addRow(tr("EI численно, 0 = аналитически"), ei);
      inspectorForm_->addRow(temp);
      inspectorForm_->addRow(tr("Верх/лево, °C"), tu);
      inspectorForm_->addRow(tr("Низ/право, °C"), tl);
      if (usesStiffnessSet) {
        eiPreset->setEnabled(false);
        ea->setEnabled(false);
        ei->setEnabled(false);
      }
      auto *apply = new QPushButton(tr("Применить"));
      inspectorForm_->addRow(apply);
      connect(apply, &QPushButton::clicked, this,
        [this,id,from,to,h,eiPreset,alphaPreset,hs,he,qx,qy,ea,ei,temp,tu,tl] {
          try {
            auto draft = mohr::clone_document(*document_);
            mohr::document_set_rod(*draft, selectedIndex_, utf8(id->text()),
              from->currentIndex(), to->currentIndex(), h->value(),
              hs->isChecked(), he->isChecked(),
              eiPreset->currentData().toInt(), alphaPreset->currentData().toInt());
            mohr::document_set_fem_rod(*draft, selectedIndex_,
                                        qx->value(), qy->value(), ea->value(), ei->value());
            mohr::document_set_temperature(*draft, selectedIndex_, temp->isChecked(),
                                            tu->value(), tl->value());
            document_ = std::move(draft);
            femSolved_ = false;
            refresh();
          } catch (const std::exception &e) { showError(e.what()); }
        });
      auto *pointLoad = new QPushButton(tr("Добавить сосредоточенную нагрузку…"));
      inspectorForm_->addRow(pointLoad);
      connect(pointLoad, &QPushButton::clicked, this, [this] {
        QDialog d(this); d.setWindowTitle(tr("Нагрузка на стержне"));
        QFormLayout form(&d);
        auto *xi = number(0.5), *fx = number(), *fy = number(), *mz = number();
        xi->setRange(0, 1);
        form.addRow(tr("Относительное положение 0…1"), xi);
        form.addRow("Fx", fx); form.addRow("Fy", fy); form.addRow("Mz", mz);
        QDialogButtonBox buttons(QDialogButtonBox::Ok | QDialogButtonBox::Cancel);
        form.addRow(&buttons);
        connect(&buttons, &QDialogButtonBox::accepted, &d, &QDialog::accept);
        connect(&buttons, &QDialogButtonBox::rejected, &d, &QDialog::reject);
        if (d.exec() == QDialog::Accepted) try {
          mohr::document_add_point_load(*document_, selectedIndex_, xi->value(), fx->value(),
                                        fy->value(), mz->value());
          femSolved_ = false;
          refresh();
        } catch (const std::exception &e) { showError(e.what()); }
      });
      const auto loads = mohr::document_point_loads(*document_);
      for (const auto &load : loads) {
        if (static_cast<int>(load.rod) != selectedIndex_) continue;
        auto *removeLoad = new QPushButton(tr("Удалить нагрузку x/L=%1, Fx=%2, Fy=%3, M=%4")
          .arg(load.xi).arg(load.fx).arg(load.fy).arg(load.mz));
        inspectorForm_->addRow(removeLoad);
        connect(removeLoad, &QPushButton::clicked, this, [this,load] {
          try {
            mohr::document_remove_point_load(*document_, load.rod, load.index);
            femSolved_ = false;
            refresh();
          } catch (const std::exception &e) { showError(e.what()); }
        });
      }
      auto *remove = new QPushButton(tr("Удалить стержень"));
      inspectorForm_->addRow(remove);
      connect(remove, &QPushButton::clicked, this, [this] {
        if (QMessageBox::question(this, tr("Удалить стержень"),
              tr("Удалить выбранный стержень?")) != QMessageBox::Yes) return;
        try {
          mohr::document_remove_rod(*document_, selectedIndex_);
          selectedIndex_ = -1; femSolved_ = false; refresh();
        } catch (const std::exception &e) { showError(e.what()); }
      });
    }
  } catch (const std::exception &e) { showError(e.what()); }
}
void MainWindow::newProject() {
  if (worker_) return;
  document_ = mohr::new_document(); selectedIndex_ = -1; femSolved_ = false;
  forceSupportTable_->setRowCount(0);
  forceHingeTable_->setRowCount(0);
  forceMemberCutTable_->setRowCount(0);
  forceChoiceRevision_ = std::numeric_limits<quint64>::max();
  forceMethodSolved_ = false;
  for (auto *view : views_) view->resetView();
  refresh();
}
void MainWindow::openProject() {
  const QString path = QFileDialog::getOpenFileName(this, tr("Открыть проект"), {},
                                                     tr("Проект Mohr (*.mohr.ron)"));
  if (path.isEmpty()) return;
  openPath(path);
}
void MainWindow::openPath(const QString &path) {
  try {
    auto loaded = mohr::load_document(utf8(path));
    const QString migrationWarning = qs(mohr::document_migration_warning(*loaded));
    document_ = std::move(loaded);
    femSolved_ = false; selectedIndex_ = -1;
    forceSupportTable_->setRowCount(0);
    forceHingeTable_->setRowCount(0);
    forceMemberCutTable_->setRowCount(0);
    forceChoiceRevision_ = std::numeric_limits<quint64>::max();
    forceMethodSolved_ = false;
    refresh();
    for (auto *view : views_) view->resetView();
    if (!migrationWarning.isEmpty())
      QMessageBox::warning(this, tr("Обновление старого проекта"), migrationWarning);
  } catch (const std::exception &e) { showError(e.what()); }
}
QString MainWindow::pathForSave() {
  QDialog dialog(this);
  dialog.setWindowTitle(tr("Сохранить схему"));
  QFormLayout form(&dialog);
  auto *name = new QLineEdit(tr("Схема"));
  name->setValidator(new QRegularExpressionValidator(
    QRegularExpression("[\\p{L}\\p{N}_ -]+"), name));
  auto *folder = new QLineEdit(
    QStandardPaths::writableLocation(QStandardPaths::DocumentsLocation));
  auto *choose = new QPushButton(tr("Выбрать папку…"));
  form.addRow(tr("Название"), name);
  form.addRow(tr("Сохранить в"), folder);
  form.addRow(QString(), choose);
  form.addRow(new QLabel(tr("Папка проекта будет создана автоматически. Файл: <название>.mohr.ron")));
  connect(choose, &QPushButton::clicked, &dialog, [this,folder] {
    const QString selected = QFileDialog::getExistingDirectory(this, tr("Расположение проектов"),
      folder->text());
    if (!selected.isEmpty()) folder->setText(selected);
  });
  auto *buttons = new QDialogButtonBox(QDialogButtonBox::Ok | QDialogButtonBox::Cancel);
  form.addRow(buttons);
  connect(buttons, &QDialogButtonBox::accepted, &dialog, &QDialog::accept);
  connect(buttons, &QDialogButtonBox::rejected, &dialog, &QDialog::reject);
  if (dialog.exec() != QDialog::Accepted || name->text().trimmed().isEmpty()) return {};
  const QString projectName = name->text().trimmed();
  return QDir(folder->text()).filePath(projectName + "/" + projectName + ".mohr.ron");
}
bool MainWindow::saveProject(bool choosePath) {
  try {
    rust::Vec<mohr::ForceSupportReleaseDto> supports;
    rust::Vec<mohr::ForceHingeCutDto> hinges;
    rust::Vec<std::uint32_t> memberCuts;
    rust::Vec<mohr::ForceSectionCutDto> sectionCuts;
    if (!collectForceMethodChoices(supports, hinges, memberCuts, sectionCuts)) return false;
    mohr::document_set_force_method_request(*document_, std::move(supports),
      std::move(hinges), std::move(memberCuts), std::move(sectionCuts),
      forceEducational_->isChecked(), forceSymmetry_->isChecked(),
      forceAxial_->isChecked(), forceForce_->isChecked(),
      forceThermal_->isChecked(), forceKinematic_->isChecked());
    const QString existing = qs(mohr::document_path(*document_));
    const QString path = choosePath || existing.isEmpty() ? pathForSave() : existing;
    if (path.isEmpty()) return false;
    const QString saved = qs(mohr::document_save(*document_, utf8(path)));
    statusBar()->showMessage(tr("Сохранено: ") + saved, 10000);
    updateTitle();
    return true;
  } catch (const std::exception &e) { showError(e.what()); return false; }
}
void MainWindow::exportWord() {
  if (!femSolved_ && !forceMethodSolved_) {
    showError(tr("Сначала выполните расчёт МКЭ или метод сил"));
    return;
  }
  rust::Vec<mohr::ForceSupportReleaseDto> supports;
  rust::Vec<mohr::ForceHingeCutDto> hinges;
  rust::Vec<std::uint32_t> memberCuts;
  rust::Vec<mohr::ForceSectionCutDto> sectionCuts;
  if (!collectForceMethodChoices(supports, hinges, memberCuts, sectionCuts)) return;
  try {
    mohr::document_set_force_method_request(*document_, std::move(supports),
      std::move(hinges), std::move(memberCuts), std::move(sectionCuts),
      forceEducational_->isChecked(), forceSymmetry_->isChecked(),
      forceAxial_->isChecked(), forceForce_->isChecked(),
      forceThermal_->isChecked(), forceKinematic_->isChecked());
  } catch (const std::exception &error) { showError(QString::fromUtf8(error.what())); return; }
  if (qs(mohr::document_path(*document_)).isEmpty() && !saveProject(false)) return;
  try {
    const QString path = qs(mohr::document_export_word(*document_, forceReportDiagrams()));
    statusBar()->showMessage(tr("Отчёт сохранён: ") + path, 15000);
  } catch (const std::exception &e) { showError(e.what()); }
}

rust::Vec<mohr::ForceReportDiagramDto> MainWindow::forceReportDiagrams() const {
  rust::Vec<mohr::ForceReportDiagramDto> images;
  if (!forceMethodSolved_) return images;

  const auto nodes = mohr::document_force_method_nodes(*document_, -2);
  const auto rods = mohr::document_force_method_rods(*document_);
  const auto originalNodes = mohr::document_nodes(*document_);
  const auto originalRods = mohr::document_rods(*document_);
  QVector<QPointF> points;
  QStringList nodeNames;
  QVector<bool> hinges;
  QVector<QPair<int, int>> edges;
  QStringList rodNames;
  QVector<bool> localAxes;
  QVector<bool> cuts;
  QSet<std::uint32_t> cutIndices;
  for (const auto index : mohr::document_force_method_saved_member_cuts(*document_))
    cutIndices.insert(index);
  for (const auto &node : nodes) {
    points.append(QPointF(node.x, node.y));
    nodeNames << qs(node.id);
    hinges.append(false);
  }
  for (const auto &rod : rods) {
    edges.append({static_cast<int>(rod.start), static_cast<int>(rod.end)});
    rodNames << qs(rod.id);
    localAxes.append(rod.local_axis_from_end);
    cuts.append(cutIndices.contains(rod.index));
    if (rod.hinge_start && rod.start < static_cast<std::uint32_t>(hinges.size()))
      hinges[rod.start] = true;
    if (rod.hinge_end && rod.end < static_cast<std::uint32_t>(hinges.size()))
      hinges[rod.end] = true;
  }

  FrameView preview;
  ViewColors paper;
  paper.canvas = QColor("#ffffff");
  paper.frame = QColor("#27343e");
  paper.secondary = QColor("#697782");
  paper.dimensions = QColor("#a3abb1");
  paper.diagrams = QColor("#bf5a20");
  preview.beginUpdate();
  preview.setReportMode(true);
  preview.setEducationalRounding(forceEducational_->isChecked());
  preview.setColors(paper);
  preview.setModel(points, nodeNames, edges, rodNames);
  preview.setHingeNodes(hinges);
  preview.setLocalAxisDirections(localAxes);
  preview.setDiagramOnly(true);
  preview.setUseLocalAxesForDiagram(true);
  preview.setShowLoadsOnDiagram(false);
  preview.setShowValues(true);
  preview.endUpdate();

  const auto units = mohr::document_force_method_units(*document_);
  QVector<std::uint8_t> stages;
  if (forceForce_->isChecked()) stages.append(0);
  stages.append(1);
  stages.append(2);
  for (const auto &component : mohr::document_force_method_components(*document_))
    if (component.stage > 2) stages.append(component.stage);
  for (const std::uint8_t stage : stages) {
    const std::uint32_t count = stage == 1 ? static_cast<std::uint32_t>(units.size()) : 1;
    if (stage == 2 || stage >= 5) {
      QVector<QPointF> originalPoints;
      QStringList originalNames, originalRodNames;
      QVector<bool> originalHinges, originalLocalAxes;
      QVector<QPair<int, int>> originalEdges;
      for (const auto &node : originalNodes) {
        originalPoints.append(QPointF(node.x, node.y));
        originalNames << qs(node.id);
        originalHinges.append(false);
      }
      for (const auto &rod : originalRods) {
        originalEdges.append({static_cast<int>(rod.start), static_cast<int>(rod.end)});
        originalRodNames << qs(rod.id);
        originalLocalAxes.append(rod.local_axis_from_end);
        if (rod.hinge_start && rod.start < static_cast<std::uint32_t>(originalHinges.size()))
          originalHinges[rod.start] = true;
        if (rod.hinge_end && rod.end < static_cast<std::uint32_t>(originalHinges.size()))
          originalHinges[rod.end] = true;
      }
      preview.beginUpdate();
      preview.setModel(originalPoints, originalNames, originalEdges, originalRodNames);
      preview.setHingeNodes(originalHinges);
      preview.setLocalAxisDirections(originalLocalAxes);
      preview.endUpdate();
    }
    preview.setCutRods(stage == 2 || stage >= 5
      ? QVector<bool>(originalRods.size(), false) : cuts);
    for (std::uint32_t unit = 0; unit < count; ++unit) {
      for (std::uint8_t field = 0; field < 3; ++field) {
        QVector<mohr::CurvePointDto> curve;
        for (const auto &sample : mohr::document_force_method_curve(*document_, stage, unit, field))
          curve.append(sample);
        preview.setDiagramPositiveAlongLocalY(field != 0);
        preview.setDiagram(curve, QStringList{"M", "N", "Q"}.at(field), paper.diagrams,
                           displayDecimals_);
        const QByteArray png = preview.renderReportPng();
        if (png.isEmpty()) throw std::runtime_error("Не удалось создать изображение эпюры для отчёта");
        mohr::ForceReportDiagramDto image;
        image.stage = stage;
        image.unit_case = unit;
        image.field = field;
        for (const char byte : png)
          image.png.push_back(static_cast<std::uint8_t>(byte));
        images.push_back(std::move(image));
      }
    }
  }
  return images;
}
void MainWindow::updateTitle() {
  const QString path = qs(mohr::document_path(*document_));
  setWindowTitle((path.isEmpty() ? tr("Новая схема") : QFileInfo(path).fileName()) +
                 " — Mohr Frame 1.0.4-pre.2");
}
void MainWindow::restoreUiSettings() {
  QSettings s;
  restoreGeometry(s.value("window/geometry").toByteArray());
  restoreState(s.value("window/state").toByteArray());
  displayDecimals_ = s.value("display/decimals", 2).toInt();
  reactionActual_ = s.value("display/reactionActual", true).toBool();
  showValues_ = s.value("display/ordinates", true).toBool();
  showTemperatures_ = s.value("display/temperaturesOnScheme", false).toBool();
  showTemperaturesAction_->setChecked(showTemperatures_);
  themeIndex_ = s.value("display/theme", 2).toInt();
  colors_ = themeColors(themeIndex_);
  customColors_ = s.value("colors/customized", false).toBool();
  auto readColor = [&s](const QString &key, QColor &target) {
    const QColor stored(s.value("colors/" + key).toString());
    if (stored.isValid()) target = stored;
  };
  if (customColors_) {
    readColor("frame", colors_.frame);
    readColor("loads", colors_.loads);
    readColor("reactions", colors_.reactions);
    readColor("diagrams", colors_.diagrams);
    readColor("supports", colors_.supports);
    readColor("motions", colors_.motions);
    readColor("temperatures", colors_.temperatures);
  }
  applyTheme(themeIndex_);
  const QVariantMap heights = s.value("canvas/heights").toMap();
  for (auto it = heights.begin(); it != heights.end(); ++it)
    diagramHeights_.insert(it.key().toInt(), it.value().toDouble());
  manualSceneTabs_->setCurrentIndex(s.value("canvas/manualTabV3", 0).toInt());
  floorTabs_->setCurrentIndex(s.value("canvas/floorTab", 0).toInt());
  floorSideChoice_->setCurrentIndex(s.value("canvas/floorFromRight", true).toBool() ? 0 : 1);
  floorPinChoice_->setCurrentIndex(s.value("canvas/floorPinOnRight", true).toBool() ? 0 : 1);
  femSceneTabs_->setCurrentIndex(s.value("canvas/femTabV2", 0).toInt());
  for (int i = 0; i < 14; ++i) {
    const QString zoomKey = QString("canvas/%1/zoom").arg(i);
    if (s.contains(zoomKey)) views_[i]->setZoom(s.value(zoomKey).toDouble());
    const int key = i == 8 ? 800 + floorField_
      : i == 4 ? 400 + femCase_*10 + femField_
      : i == 5 ? 500 + manualFields_[0]
      : i*100 + (i == 1 || i == 2 ? manualFields_[i] : 0);
    views_[i]->setDiagramHeight(diagramHeights_.value(key, 1.0));
    views_[i]->horizontalScrollBar()->setValue(s.value(QString("canvas/%1/x").arg(i), 0).toInt());
    views_[i]->verticalScrollBar()->setValue(s.value(QString("canvas/%1/y").arg(i), 0).toInt());
    views_[i]->setShowValues(showValues_);
    views_[i]->setColors(colors_);
  }
}
void MainWindow::saveUiSettings() {
  QSettings s;
  s.setValue("window/geometry", saveGeometry());
  s.setValue("window/state", saveState());
  s.setValue("display/decimals", displayDecimals_);
  s.setValue("display/reactionActual", reactionActual_);
  s.setValue("display/ordinates", showValues_);
  s.setValue("display/temperaturesOnScheme", showTemperatures_);
  s.setValue("display/theme", themeIndex_);
  if (!customColors_) s.remove("colors");
  else {
    s.setValue("colors/customized", true);
    s.setValue("colors/frame", colors_.frame.name());
    s.setValue("colors/loads", colors_.loads.name());
    s.setValue("colors/reactions", colors_.reactions.name());
    s.setValue("colors/diagrams", colors_.diagrams.name());
    s.setValue("colors/supports", colors_.supports.name());
    s.setValue("colors/motions", colors_.motions.name());
    s.setValue("colors/temperatures", colors_.temperatures.name());
  }
  QVariantMap heights;
  for (auto it = diagramHeights_.begin(); it != diagramHeights_.end(); ++it)
    heights.insert(QString::number(it.key()), it.value());
  s.setValue("canvas/manualTabV3", manualSceneTabs_->currentIndex());
  s.setValue("canvas/floorTab", floorTabs_->currentIndex());
  s.setValue("canvas/floorFromRight", floorFromRight_);
  s.setValue("canvas/floorPinOnRight", floorPinOnRight_);
  s.setValue("canvas/femTabV2", femSceneTabs_->currentIndex());
  for (int i = 0; i < 14; ++i) {
    const int key = i == 8 ? 800 + floorField_
      : i == 4 ? 400 + femCase_*10 + femField_
      : i == 5 ? 500 + manualFields_[0]
      : i*100 + (i == 1 || i == 2 ? manualFields_[i] : 0);
    heights.insert(QString::number(key), views_[i]->diagramHeight());
    s.setValue(QString("canvas/%1/zoom").arg(i), views_[i]->zoom());
    s.setValue(QString("canvas/%1/x").arg(i), views_[i]->horizontalScrollBar()->value());
    s.setValue(QString("canvas/%1/y").arg(i), views_[i]->verticalScrollBar()->value());
  }
  s.setValue("canvas/heights", heights);
}

void MainWindow::geometryEditor() {
  if (worker_) return;
  GeometryEditor dialog(*document_, this);
  if (dialog.exec() != QDialog::Accepted) return;
  selectedIndex_ = -1;
  femSolved_ = false;
  refresh();
  for (auto *view : views_) view->resetView();
}

void MainWindow::propertyEditor() {
  if (worker_) return;
  PropertyEditor dialog(*document_, this);
  if (dialog.exec() != QDialog::Accepted) return;
  femSolved_ = false;
  forceMethodSolved_ = false;
  refresh();
}

void MainWindow::stiffnessEditor(int mode) {
  if (worker_) return;
  const auto selectedMode = mode == 0 ? StiffnessEditor::Mode::Stiffness
                            : mode == 1 ? StiffnessEditor::Mode::Thermal
                                        : StiffnessEditor::Mode::Assignments;
  StiffnessEditor dialog(*document_, selectedMode, this);
  if (dialog.exec() != QDialog::Accepted) return;
  femSolved_ = false;
  forceMethodSolved_ = false;
  refresh();
}

void MainWindow::motionEditor() {
  struct Row {
    int node;
    QString support;
    double normal;
    std::array<bool, 4> enabled = {};
    std::array<double, 4> displacement = {};
  };
  const auto nodes = mohr::document_nodes(*document_);
  const auto motions = mohr::document_motions(*document_);
  QVector<Row> rows;
  for (const auto &node : nodes) {
    Row row{static_cast<int>(node.index), {}, node.normal_deg};
    switch (node.support) {
      case 1:
        row.support = tr("Заделка");
        row.enabled = {true, true, true, false};
        break;
      case 2:
        row.support = tr("Неподвижный шарнир");
        row.enabled = {true, true, false, false};
        break;
      case 3:
      case 4: {
        const double angle = node.normal_deg * std::acos(-1.0) / 180.0;
        const int direction = std::abs(std::sin(angle)) < 1e-10 ? 0
          : std::abs(std::cos(angle)) < 1e-10 ? 1 : 3;
        row.support = node.support == 3 ? tr("Подвижный шарнир")
                                        : tr("Скользящая заделка");
        row.enabled[direction] = true;
        if (node.support == 4) row.enabled[2] = true;
        break;
      }
      default: continue;
    }
    for (const auto &motion : motions) {
      const int direction = static_cast<int>(motion.direction);
      if (static_cast<int>(motion.node) == row.node && direction >= 0 && direction < 4
          && row.enabled[direction] && (direction != 3
            || std::abs(motion.normal_deg - row.normal) < 1e-9))
        row.displacement[direction] = motion.displacement;
    }
    rows.append(row);
  }

  QDialog dialog(this);
  dialog.setWindowTitle(tr("Таблица смещений опор"));
  dialog.resize(760, 500);
  QVBoxLayout layout(&dialog);
  auto *targetRow = new QHBoxLayout;
  targetRow->addWidget(new QLabel(tr("Искомая точка:")));
  auto *target = choice(pointNames(), static_cast<int>(mohr::document_target_node(*document_)));
  targetRow->addWidget(target, 1);
  layout.addLayout(targetRow);
  auto *hint = new QLabel(tr("Введите только смещения по действующим связям опор. "
                             "cX: вправо; cY: вверх; cφ: против часовой стрелки; "
                             "cN: вдоль нормали наклонной опоры. "
                             "Реакции единичных систем программа найдёт при расчёте МКЭ."));
  hint->setWordWrap(true);
  layout.addWidget(hint);
  auto *table = new QTableWidget(rows.size(), 6);
  table->setHorizontalHeaderLabels({tr("Точка"), tr("Тип опоры"),
    tr("cX"), tr("cY"), tr("cφ"), tr("cN")});
  table->horizontalHeader()->setSectionResizeMode(QHeaderView::Stretch);
  table->horizontalHeader()->setSectionResizeMode(0, QHeaderView::ResizeToContents);
  table->horizontalHeader()->setSectionResizeMode(1, QHeaderView::ResizeToContents);
  table->verticalHeader()->setVisible(false);
  QVector<std::array<QDoubleSpinBox *, 4>> editors;
  for (int i = 0; i < rows.size(); ++i) {
    const auto &row = rows[i];
    for (const auto &[column, value] : {
      std::pair{0, qs(nodes[row.node].id)}, std::pair{1, row.support}}) {
      auto *item = new QTableWidgetItem(value);
      item->setFlags(item->flags() & ~Qt::ItemIsEditable);
      table->setItem(i, column, item);
    }
    std::array<QDoubleSpinBox *, 4> fields = {};
    for (int direction = 0; direction < 4; ++direction) {
      if (row.enabled[direction]) {
        auto *input = number(row.displacement[direction], 5);
        input->setSingleStep(0.00001);
        if (direction == 3) input->setToolTip(tr("Нормаль: %1°").arg(row.normal));
        table->setCellWidget(i, direction + 2, input);
        fields[direction] = input;
      } else {
        auto *item = new QTableWidgetItem("—");
        item->setFlags(item->flags() & ~Qt::ItemIsEditable);
        table->setItem(i, direction + 2, item);
      }
    }
    editors.append(fields);
  }
  layout.addWidget(table, 1);
  auto *note = new QLabel(tr("После сохранения смещений выполните расчёт МКЭ. "
                             "Выберите нужные направления X, Y, φ в составе расчёта. "
                             "Кинематическое перемещение вычисляется как −ΣRᵢ·cᵢ "
                             "с округлением вкладов и суммы до 0,00001."));
  note->setWordWrap(true);
  layout.addWidget(note);
  auto *buttons = new QDialogButtonBox(QDialogButtonBox::Cancel);
  auto *calculate = buttons->addButton(tr("Сохранить смещения"), QDialogButtonBox::AcceptRole);
  calculate->setEnabled(!rows.isEmpty());
  layout.addWidget(buttons);
  connect(buttons, &QDialogButtonBox::rejected, &dialog, &QDialog::reject);
  connect(calculate, &QPushButton::clicked, &dialog, [this, rows, motions, editors, target, &dialog] {
    try {
      auto draft = mohr::clone_document(*document_);
      mohr::document_set_target(*draft, target->currentIndex());
      for (const auto &motion : motions)
        mohr::document_remove_support_motion(*draft, motion.node, motion.direction);
      for (int i = 0; i < rows.size(); ++i) {
        const auto &row = rows[i];
        for (int direction = 0; direction < 4; ++direction) {
          if (!row.enabled[direction]) continue;
          mohr::document_set_support_motion(*draft, row.node, direction, row.normal,
            editors[i][direction]->value(), 0.0, 0.0, 0.0);
        }
      }
      document_ = std::move(draft);
      femSolved_ = false;
      forceMethodSolved_ = false;
      refresh();
      dialog.accept();
    } catch (const std::exception &e) { showError(e.what()); }
  });
  dialog.exec();
}

void MainWindow::settingsEditor() {
  QDialog dialog(this);
  dialog.setWindowTitle(tr("Настройки"));
  dialog.resize(590, 510);
  QVBoxLayout layout(&dialog);
  auto *sections = new QTabWidget;
  layout.addWidget(sections);
  const auto current = mohr::document_settings(*document_);

  auto *appearance = new QWidget;
  QFormLayout appearanceForm(appearance);
  auto *theme = choice({tr("Системная"), tr("Светлая"), tr("Тёмная")}, themeIndex_);
  appearanceForm.addRow(tr("Тема"), theme);
  ViewColors chosenColors = colors_;
  bool chosenCustom = customColors_;
  QVector<QPair<QPushButton*, QColor*>> pickers;
  auto updatePicker = [](QPushButton *button, const QColor &color) {
    button->setText(color.name().toUpper());
    button->setStyleSheet(QString("background:%1; color:%2;")
      .arg(color.name(), color.lightness() < 130 ? "white" : "black"));
  };
  auto addColor = [&](const QString &name, QColor &value) {
    auto *button = new QPushButton;
    QColor *target = &value;
    updatePicker(button, value);
    appearanceForm.addRow(name, button);
    pickers.append({button, target});
    connect(button, &QPushButton::clicked, &dialog, [&, button, target] {
      const QColor selected = QColorDialog::getColor(*target, &dialog, tr("Выбор цвета"));
      if (selected.isValid()) {
        *target = selected;
        chosenCustom = true;
        updatePicker(button, selected);
      }
    });
  };
  addColor(tr("Стержни и точки"), chosenColors.frame);
  addColor(tr("Заданные силы и нагрузки"), chosenColors.loads);
  addColor(tr("Реакции опор"), chosenColors.reactions);
  addColor(tr("Эпюры и ординаты"), chosenColors.diagrams);
  addColor(tr("Опоры"), chosenColors.supports);
  addColor(tr("Смещения опор"), chosenColors.motions);
  addColor(tr("Температуры"), chosenColors.temperatures);
  connect(theme, &QComboBox::currentIndexChanged, &dialog, [&](int index) {
    chosenColors = themeColors(index);
    chosenCustom = false;
    for (const auto &picker : pickers) updatePicker(picker.first, *picker.second);
  });
  sections->addTab(appearance, tr("Оформление"));

  auto *calculation = new QWidget;
  QFormLayout calculationForm(calculation);
  auto *decimals = new QSpinBox;
  decimals->setRange(0, 12); decimals->setValue(displayDecimals_);
  auto *direction = choice({tr("По глобальным осям"), tr("Фактическая")},
                           reactionActual_ ? 1 : 0);
  auto *rounding = new QCheckBox(tr("Влияние округления на весь расчёт"));
  rounding->setChecked(current.rounding);
  calculationForm.addRow(tr("Знаков после запятой"), decimals);
  calculationForm.addRow(tr("Направление реакций"), direction);
  calculationForm.addRow(rounding);
  sections->addTab(calculation, tr("Расчёт"));

  auto *axes = new QWidget;
  QFormLayout axesForm(axes);
  auto *axisMode = choice({tr("От начальной точки к конечной"),
                           tr("Автоматически вправо, для вертикали вверх")},
                          current.local_axis_mode);
  axesForm.addRow(tr("Местная X по умолчанию"), axisMode);
  axesForm.addRow(new QLabel(tr("Местная Y — поворот X против часовой стрелки.\n"
                                "Отдельный стержень можно развернуть на вкладке «Местные оси».\n"
                                "Выбор сохраняется в файле проекта.")));
  sections->addTab(axes, tr("Оси"));

  auto *buttons = new QDialogButtonBox(QDialogButtonBox::Ok | QDialogButtonBox::Cancel);
  layout.addWidget(buttons);
  connect(buttons, &QDialogButtonBox::accepted, &dialog, &QDialog::accept);
  connect(buttons, &QDialogButtonBox::rejected, &dialog, &QDialog::reject);
  if (dialog.exec() != QDialog::Accepted) return;
  themeIndex_ = theme->currentIndex();
  colors_ = chosenColors;
  customColors_ = chosenCustom;
  applyTheme(themeIndex_);
  for (auto *view : views_) view->setColors(colors_);
  displayDecimals_ = decimals->value();
  reactionActual_ = direction->currentIndex() == 1;
  const bool roundingChanged = current.rounding != rounding->isChecked() ||
    (rounding->isChecked() && current.decimals != displayDecimals_);
  const bool axesChanged = current.local_axis_mode != axisMode->currentIndex();
  if (current.rounding != rounding->isChecked() || current.decimals != displayDecimals_)
    mohr::document_set_rounding(*document_, rounding->isChecked(), displayDecimals_);
  if (axesChanged) mohr::document_set_local_axis_mode(*document_, axisMode->currentIndex());
  if (roundingChanged || axesChanged) femSolved_ = false;
  refresh();
  saveUiSettings();
}
void MainWindow::importProject(bool xlsx) {
  const QString path = xlsx
    ? QFileDialog::getOpenFileName(this, tr("Импорт Excel"), {}, tr("Excel (*.xlsx)"))
    : QFileDialog::getExistingDirectory(this, tr("Папка согласованных CSV"));
  if (path.isEmpty()) return;
  try {
    auto draft = xlsx ? mohr::import_xlsx_draft(utf8(path))
                      : mohr::import_csv_draft(utf8(path));
    QDialog preview(this);
    preview.setWindowTitle(tr("Предварительный просмотр импорта"));
    preview.resize(760, 520);
    QVBoxLayout layout(&preview);
    layout.addWidget(new QLabel(qs(mohr::import_draft_summary(*draft))));
    auto *tables = new QTabWidget;
    auto *table = new QTableWidget;
    table->setColumnCount(3); table->setHorizontalHeaderLabels({tr("Точка"), "X", "Y"});
    const auto points = mohr::import_draft_nodes(*draft);
    table->setRowCount(static_cast<int>(points.size()));
    for (int row = 0; row < static_cast<int>(points.size()); ++row) {
      put(table,row,0,qs(points[row].id)); put(table,row,1,QString::number(points[row].x));
      put(table,row,2,QString::number(points[row].y));
    }
    table->setEditTriggers(QAbstractItemView::NoEditTriggers);
    table->horizontalHeader()->setSectionResizeMode(QHeaderView::Stretch);
    tables->addTab(table, tr("Точки"));
    auto *rodTable = new QTableWidget;
    rodTable->setColumnCount(4);
    rodTable->setHorizontalHeaderLabels({tr("Стержень"), tr("Начало"), tr("Конец"), "h"});
    const auto importedRods = mohr::import_draft_rods(*draft);
    rodTable->setRowCount(static_cast<int>(importedRods.size()));
    for (int row = 0; row < static_cast<int>(importedRods.size()); ++row) {
      const auto &rod = importedRods[row];
      put(rodTable,row,0,qs(rod.id));
      put(rodTable,row,1,qs(points.at(rod.start).id));
      put(rodTable,row,2,qs(points.at(rod.end).id));
      put(rodTable,row,3,QString::number(rod.h));
    }
    rodTable->setEditTriggers(QAbstractItemView::NoEditTriggers);
    rodTable->horizontalHeader()->setSectionResizeMode(QHeaderView::Stretch);
    tables->addTab(rodTable, tr("Стержни"));
    layout.addWidget(tables);
    auto *buttons = new QDialogButtonBox(QDialogButtonBox::Ok | QDialogButtonBox::Cancel);
    layout.addWidget(buttons);
    connect(buttons, &QDialogButtonBox::accepted, &preview, &QDialog::accept);
    connect(buttons, &QDialogButtonBox::rejected, &preview, &QDialog::reject);
    if (preview.exec() == QDialog::Accepted) {
      mohr::document_apply_import(*document_, std::move(draft));
      femSolved_ = false; selectedIndex_ = -1;
      refresh();
      for (auto *view : views_) view->resetView();
    }
  } catch (const std::exception &e) {
    QDialog errors(this);
    errors.setWindowTitle(tr("Ошибки импорта"));
    errors.resize(760, 440);
    QVBoxLayout layout(&errors);
    layout.addWidget(new QLabel(tr("Проверьте указанные таблицы, строки и столбцы. Текущий проект не изменён.")));
    auto *details = new QTextEdit;
    details->setReadOnly(true);
    details->setPlainText(QString::fromUtf8(e.what()));
    layout.addWidget(details);
    auto *close = new QDialogButtonBox(QDialogButtonBox::Close);
    layout.addWidget(close);
    connect(close, &QDialogButtonBox::rejected, &errors, &QDialog::reject);
    errors.exec();
  }
}
void MainWindow::solveFem() {
  if (worker_) return;
  auto snapshot = mohr::clone_document(*document_);
  const auto revision = mohr::document_revision(*document_);
  auto *worker = new FemWorker(std::move(snapshot), this);
  worker_ = worker;
  statusBar()->showMessage(tr("МКЭ: расчёт выполняется…"));
  connect(worker, &QThread::finished, this, [this,worker,revision] {
    if (mohr::document_revision(*document_) == revision) {
      if (worker->error.isEmpty()) {
        try {
          mohr::document_transfer_fem(*worker->result);
          document_ = std::move(worker->result);
          femSolved_ = true;
          refresh();
          statusBar()->showMessage(tr("МКЭ: %1 мс; данные сцены: %2 мс; отрисовка: %3 мс")
            .arg(worker->solveMs, 0, 'f', 1).arg(lastPrepareMs_, 0, 'f', 1)
            .arg(lastSceneMs_, 0, 'f', 1), 15000);
        } catch (const std::exception &e) { showError(e.what()); }
      } else showError(worker->error);
    } else statusBar()->showMessage(tr("Результат старой редакции отброшен"), 10000);
    worker_ = nullptr; worker->deleteLater();
  });
  worker->start();
}
void MainWindow::solveFloor() {
  if (!femSolved_) { showError(tr("Сначала выполните расчёт МКЭ")); return; }
  try {
    mohr::document_solve_floor(*document_);
    refreshScene();
    tabs_->setCurrentIndex(0);
    manualSceneTabs_->setCurrentIndex(2);
    refreshResults();
    statusBar()->showMessage(tr("Поэтажная схема рассчитана"), 10000);
  } catch (const std::exception &e) {
    showError(QString::fromUtf8(e.what()));
  }
}
bool MainWindow::collectForceMethodChoices(
    rust::Vec<mohr::ForceSupportReleaseDto> &supports,
    rust::Vec<mohr::ForceHingeCutDto> &hinges,
    rust::Vec<std::uint32_t> &memberCuts,
    rust::Vec<mohr::ForceSectionCutDto> &sectionCuts) {
    const auto nodes = mohr::document_nodes(*document_);
    const auto rods = mohr::document_rods(*document_);
    QHash<QString, unsigned int> nodeIndices;
    QHash<QString, unsigned int> rodIndices;
    for (const auto &node : nodes) nodeIndices.insert(qs(node.id), node.index);
    for (const auto &rod : rods) rodIndices.insert(qs(rod.id), rod.index);
    for (int row = 0; row < forceSupportTable_->rowCount(); ++row) {
      const QString id = cell(forceSupportTable_, row, 0);
      auto *primary = qobject_cast<QComboBox *>(forceSupportTable_->cellWidget(row, 2));
      auto *normal = qobject_cast<QDoubleSpinBox *>(forceSupportTable_->cellWidget(row, 3));
      if (!primary || !normal || !nodeIndices.contains(id)) continue;
      const auto &original = nodes[nodeIndices.value(id)];
      if (primary->currentData().toInt() != original.support) {
        mohr::ForceSupportReleaseDto release;
        release.node_index = nodeIndices.value(id);
        release.primary_support = primary->currentData().toInt();
        release.normal_deg = normal->value();
        supports.push_back(release);
      }
    }
    for (int row = 0; row < forceHingeTable_->rowCount(); ++row) {
      const QString id = cell(forceHingeTable_, row, 0);
      auto *enabled = qobject_cast<QCheckBox *>(forceHingeTable_->cellWidget(row, 2));
      auto *entry = qobject_cast<QLineEdit *>(forceHingeTable_->cellWidget(row, 3));
      if (!enabled || !enabled->isChecked()) continue;
      if (!entry || entry->text().trimmed().isEmpty()) {
        showError(tr("Для разреза шарнира %1 укажите отделяемую ветвь").arg(id));
        return false;
      }
      mohr::ForceHingeCutDto cut;
      cut.node_index = nodeIndices.value(id);
      const QStringList names = entry->text().split(QRegularExpression("[,;]+"), Qt::SkipEmptyParts);
      for (const QString &raw : names) {
        const QString name = raw.trimmed();
        if (!rodIndices.contains(name)) {
          showError(tr("Не найден стержень %1 для разреза %2").arg(name, id));
          return false;
        }
        cut.separated_rods.push_back(rodIndices.value(name));
      }
      hinges.push_back(std::move(cut));
    }
    for (int row = 0; row < forceMemberCutTable_->rowCount(); ++row) {
      auto *cut = qobject_cast<QCheckBox *>(forceMemberCutTable_->cellWidget(row, 2));
      if (!cut || !cut->isChecked()) continue;
      const QString id = cell(forceMemberCutTable_, row, 0);
      if (!rodIndices.contains(id)) {
        showError(tr("Стержень %1 больше не найден в схеме").arg(id));
        return false;
      }
      memberCuts.push_back(rodIndices.value(id));
    }
    for (int row = 0; row < forceSectionCutTable_->rowCount(); ++row) {
      auto *cut = qobject_cast<QCheckBox *>(forceSectionCutTable_->cellWidget(row, 2));
      auto *position = qobject_cast<QDoubleSpinBox *>(forceSectionCutTable_->cellWidget(row, 3));
      if (!cut || !cut->isChecked() || !position) continue;
      const QString id = cell(forceSectionCutTable_, row, 0);
      if (!rodIndices.contains(id)) {
        showError(tr("Стержень %1 больше не найден в схеме").arg(id));
        return false;
      }
      if (std::find(memberCuts.begin(), memberCuts.end(), rodIndices.value(id)) != memberCuts.end()) {
        showError(tr("Для стержня %1 выберите только один вид разреза").arg(id));
        return false;
      }
      mohr::ForceSectionCutDto section;
      section.rod_index = rodIndices.value(id);
      section.position = position->value();
      sectionCuts.push_back(section);
    }
    return true;
}
void MainWindow::solveForceMethod() {
  try {
    rust::Vec<mohr::ForceSupportReleaseDto> supports;
    rust::Vec<mohr::ForceHingeCutDto> hinges;
    rust::Vec<std::uint32_t> memberCuts;
    rust::Vec<mohr::ForceSectionCutDto> sectionCuts;
    if (!collectForceMethodChoices(supports, hinges, memberCuts, sectionCuts)) return;
    QElapsedTimer timer;
    timer.start();
    mohr::document_solve_force_method(*document_, std::move(supports), std::move(hinges),
      std::move(memberCuts), std::move(sectionCuts),
      forceEducational_->isChecked(), forceSymmetry_->isChecked(), forceAxial_->isChecked(),
      forceForce_->isChecked(), forceThermal_->isChecked(), forceKinematic_->isChecked());
    forceMethodSolved_ = true;
    forceDegree_->setText(qs(mohr::document_force_method_degree(*document_)));
    {
      const QSignalBlocker blocked(forceUnitChoice_);
      forceUnitChoice_->clear();
      for (const auto &label : mohr::document_force_method_units(*document_))
        forceUnitChoice_->addItem(qs(label));
      forceUnitChoice_->addItem(tr("Сумма единичных систем (без Xᵢ)"));
    }
    {
      const QSignalBlocker blocked(forceFinalComponentChoice_);
      forceFinalComponentChoice_->clear();
      for (const auto &component : mohr::document_force_method_components(*document_))
        forceFinalComponentChoice_->addItem(qs(component.label), component.stage);
    }
    rebuildForceMethodContributionChoices();
    forceEquationSystem_->setPlainText(canonicalEquationSystem(
      forceUnitChoice_->count() - 1, forceForce_->isChecked(),
      forceThermal_->isChecked(), forceKinematic_->isChecked()));
    forceEquations_->setPlainText(
      qs(mohr::document_force_method_details(*document_, 1))
      + QStringLiteral("\n\n")
      + qs(mohr::document_force_method_details(*document_, 6)));
    forceProducts_->setPlainText(qs(mohr::document_force_method_details(*document_, 2)));
    forceThermalDetails_->setPlainText(qs(mohr::document_force_method_details(*document_, 4)));
    forceKinematicDetails_->setPlainText(qs(mohr::document_force_method_details(*document_, 5)));
    forceChecks_->setPlainText(qs(mohr::document_force_method_details(*document_, 3)));
    refreshForceMethodViews();
    tabs_->setCurrentIndex(5);
    forceMethodTabs_->setCurrentIndex(1);
    refreshResults();
    statusBar()->showMessage(tr("Метод сил рассчитан за %1 мс").arg(timer.elapsed()), 10000);
  } catch (const std::exception &error) {
    forceMethodSolved_ = false;
    rebuildForceMethodContributionChoices();
    showError(QString::fromUtf8(error.what()));
  }
}

void MainWindow::rebuildForceMethodContributionChoices() {
  const QSignalBlocker unitBlocked(forceContributionUnitChoice_);
  const QSignalBlocker contributionBlocked(forceContributionComponentChoice_);
  const QSignalBlocker stepBlocked(forceSumStepChoice_);
  const QSignalBlocker componentBlocked(forceSumComponentChoice_);
  const QSignalBlocker rodBlocked(forceSumRodChoice_);
  forceContributionUnitChoice_->clear();
  forceContributionComponentChoice_->clear();
  forceSumStepChoice_->clear();
  forceSumComponentChoice_->clear();
  forceSumRodChoice_->clear();
  if (!forceMethodSolved_) {
    forceContributionLabel_->clear();
    forceSumTable_->setRowCount(0);
    return;
  }
  const auto units = mohr::document_force_method_units(*document_);
  const auto components = mohr::document_force_method_components(*document_);
  const auto contributionStage = [](int stage) { return stage == 2 ? 3 : stage == 5 ? 8 : 9; };
  int defaultSumComponent = 0;
  bool foundSumComponent = false;
  for (const auto &component : components) {
    const int stage = contributionStage(component.stage);
    forceContributionComponentChoice_->addItem(qs(component.label), stage);
    forceSumComponentChoice_->addItem(qs(component.label), stage == 3 ? 4 : stage == 8 ? 10 : 11);
    if (!foundSumComponent)
      for (std::size_t index = 0; index < units.size(); ++index)
        if (mohr::document_force_method_redundant_component(*document_, stage, index) != 0.0) {
          defaultSumComponent = forceSumComponentChoice_->count() - 1;
          foundSumComponent = true;
          break;
        }
  }
  forceSumComponentChoice_->setCurrentIndex(defaultSumComponent);
  forceSumStepChoice_->addItem(tr("Грузовая Mₚ"));
  for (std::size_t index = 0; index < units.size(); ++index) {
    forceContributionUnitChoice_->addItem(
      tr("X%1 — %2").arg(equationSubscript(index + 1), qs(units[index])),
      static_cast<int>(index));
    forceSumStepChoice_->addItem(tr("Mₚ + первые %1 вкладов").arg(index + 1));
  }
  forceContributionUnitChoice_->setCurrentIndex(units.size() == 0 ? -1 : 0);
  int defaultContribution = 0;
  for (int index = 0; index < forceContributionComponentChoice_->count(); ++index)
    if (units.size() != 0 && mohr::document_force_method_redundant_component(
        *document_, forceContributionComponentChoice_->itemData(index).toInt(), 0) != 0.0) {
      defaultContribution = index;
      break;
    }
  forceContributionComponentChoice_->setCurrentIndex(defaultContribution);
  const auto rods = mohr::document_rods(*document_);
  const auto nodes = mohr::document_nodes(*document_);
  for (const auto &rod : rods) {
    QString label = qs(rod.id);
    if (rod.start < nodes.size() && rod.end < nodes.size())
      label += tr(" (%1 → %2)").arg(qs(nodes[rod.start].id), qs(nodes[rod.end].id));
    forceSumRodChoice_->addItem(label, static_cast<int>(rod.index));
  }
  forceSumStepChoice_->setCurrentIndex(static_cast<int>(units.size()));
  forceSumRodChoice_->setCurrentIndex(0);
}

void MainWindow::refreshForceMethodSumTable() {
  if (!forceMethodSolved_ || !forceSumTable_ || forceSumRodChoice_->currentIndex() < 0) {
    if (forceSumTable_) forceSumTable_->setRowCount(0);
    return;
  }
  const auto units = mohr::document_force_method_units(*document_);
  const int sumStage = forceSumComponentChoice_->currentData().toInt();
  const int contributionStage = sumStage == 4 ? 3 : sumStage == 10 ? 8 : 9;
  const int finalStage = sumStage == 4 ? 2 : sumStage == 10 ? 5 : 6;
  const int rod = forceSumRodChoice_->currentData().toInt();
  const double t = forceSumPosition_->value();
  const int side = forceSumSideChoice_->currentIndex();
  const bool educational = forceEducational_->isChecked();
  forceSumTable_->setRowCount(static_cast<int>(units.size()) + 2);
  try {
    const double primary = mohr::document_force_method_ordinate(*document_, sumStage, 0, 0, rod, t, side);
    put(forceSumTable_, 0, 0, sumStage == 4 ? tr("Грузовая Mₚ") : tr("Начало: 0"));
    put(forceSumTable_, 0, 1, coefficientFmt(primary, displayDecimals_, educational));
    put(forceSumTable_, 0, 2, {});
    put(forceSumTable_, 0, 3, coefficientFmt(primary, displayDecimals_, educational));
    put(forceSumTable_, 0, 4, coefficientFmt(primary, displayDecimals_, educational));
    for (std::size_t index = 0; index < units.size(); ++index) {
      const int row = static_cast<int>(index) + 1;
      const double unit = mohr::document_force_method_ordinate(*document_, 1, index, 0, rod, t, side);
      const double value = mohr::document_force_method_redundant_component(
        *document_, contributionStage, index);
      const double contribution = mohr::document_force_method_ordinate(
        *document_, contributionStage, index, 0, rod, t, side);
      const double partial = mohr::document_force_method_ordinate(
        *document_, sumStage, index + 1, 0, rod, t, side);
      put(forceSumTable_, row, 0, tr("X%1·M%1").arg(index + 1));
      put(forceSumTable_, row, 1, coefficientFmt(unit, displayDecimals_, educational));
      put(forceSumTable_, row, 2, coefficientFmt(value, displayDecimals_, educational));
      put(forceSumTable_, row, 3, coefficientFmt(contribution, displayDecimals_, educational));
      put(forceSumTable_, row, 4, coefficientFmt(partial, displayDecimals_, educational));
    }
    const int last = static_cast<int>(units.size()) + 1;
    const double finalValue = mohr::document_force_method_ordinate(*document_, finalStage, 0, 0, rod, t, side);
    put(forceSumTable_, last, 0, sumStage == 4 ? tr("Итоговая M") : tr("Итоговый коэффициент M"));
    put(forceSumTable_, last, 1, {});
    put(forceSumTable_, last, 2, {});
    put(forceSumTable_, last, 3, {});
    put(forceSumTable_, last, 4, coefficientFmt(finalValue, displayDecimals_, educational));
  } catch (const std::exception &error) {
    forceSumTable_->setRowCount(0);
    statusBar()->showMessage(QString::fromUtf8(error.what()), 10000);
  }
}

void MainWindow::refreshForceMethodViews() {
  forceMethodTabs_->setTabVisible(forceMethodTabs_->indexOf(forceThermalDetails_),
                                  forceThermal_->isChecked());
  forceMethodTabs_->setTabVisible(forceMethodTabs_->indexOf(forceKinematicDetails_),
                                  forceKinematic_->isChecked());
  forceMethodTabs_->setTabVisible(forceMethodTabs_->indexOf(forceLoadPage_),
                                  forceForce_->isChecked());
  if (!forceMethodSolved_) {
    if (forceContributionUnitChoice_->count() > 0) rebuildForceMethodContributionChoices();
    const QString pending = tr("Результат не рассчитан для текущего выбора основной системы.");
    forceEquationSystem_->setPlainText(pending);
    forceUnknowns_->setPlainText(pending);
    forceEquations_->setPlainText(pending);
    forceProducts_->setPlainText(pending);
    forceThermalDetails_->setPlainText(pending);
    forceKinematicDetails_->setPlainText(pending);
    forceChecks_->setPlainText(pending);
  }
  for (int index = 9; index < 14; ++index) views_[index]->beginUpdate();
  forceUnitSchemeView_->beginUpdate();
  forceSumView_->beginUpdate();
  forceContributionView_->beginUpdate();
  for (int index = 11; index < 14; ++index)
    views_[index]->setEducationalRounding(forceEducational_->isChecked());
  forceSumView_->setEducationalRounding(forceEducational_->isChecked());
  forceContributionView_->setEducationalRounding(forceEducational_->isChecked());
  const auto originalNodes = mohr::document_nodes(*document_);
  const auto originalRods = mohr::document_rods(*document_);
  QSet<QString> selectedMemberCuts;
  for (int row = 0; row < forceMemberCutTable_->rowCount(); ++row) {
    auto *cut = qobject_cast<QCheckBox *>(forceMemberCutTable_->cellWidget(row, 2));
    if (cut && cut->isChecked())
      selectedMemberCuts.insert(cell(forceMemberCutTable_, row, 0));
  }
  auto setGeometry = [this, &selectedMemberCuts](FrameView *view,
                                                 const auto &nodes, const auto &rods) {
    QVector<QPointF> points;
    QStringList names;
    QVector<QPair<int, int>> edges;
    QStringList edgeNames;
    QVector<bool> hinges;
    QVector<bool> cuts;
    QVector<bool> localAxes;
    for (const auto &node : nodes) {
      points.append(QPointF(node.x, node.y));
      names << qs(node.id);
      hinges.append(false);
    }
    for (const auto &rod : rods) {
      edges.append({static_cast<int>(rod.start), static_cast<int>(rod.end)});
      edgeNames << qs(rod.id);
      cuts.append(selectedMemberCuts.contains(qs(rod.id))
        && view != views_[9] && view != views_[13]);
      localAxes.append(rod.local_axis_from_end);
      if (rod.hinge_start && rod.start < static_cast<unsigned int>(hinges.size()))
        hinges[rod.start] = true;
      if (rod.hinge_end && rod.end < static_cast<unsigned int>(hinges.size()))
        hinges[rod.end] = true;
    }
    view->setModel(points, names, edges, edgeNames);
    view->setHingeNodes(hinges);
    view->setCutRods(cuts, view == views_[10]);
    view->setLocalAxisDirections(localAxes);
  };
  QVector<mohr::NodeDto> schemeNodes;
  QVector<mohr::RodDto> schemeRods;
  for (const auto &node : originalNodes) schemeNodes.append(node);
  for (const auto &rod : originalRods) schemeRods.append(rod);
  setGeometry(views_[9], schemeNodes, schemeRods);
  auto visibleNodes = schemeNodes;
  auto visibleRods = schemeRods;
  if (!forceForce_->isChecked()) {
    for (auto &node : visibleNodes) node.fx = node.fy = node.mz = 0.0;
    for (auto &rod : visibleRods) rod.qx = rod.qy = 0.0;
  }
  views_[9]->setLoads(visibleNodes, visibleRods);
  views_[9]->setTemperatures(showTemperatures_ ? schemeRods : QVector<mohr::RodDto>());
  QVector<mohr::PointLoadDto> pointLoads;
  if (forceForce_->isChecked())
    for (const auto &load : mohr::document_point_loads(*document_)) pointLoads.append(load);
  views_[9]->setPointLoads(pointLoads);
  if (forceMethodSolved_) {
    QVector<mohr::ReactionDto> finalReactions;
    for (const auto &reaction : mohr::document_force_method_reactions(*document_, 2, 0))
      if (reaction.node_index < static_cast<unsigned int>(schemeNodes.size()))
        finalReactions.append(reaction);
    views_[9]->setReactions(finalReactions, reactionActual_, displayDecimals_);
    QVector<mohr::NodeDto> primaryNodes;
    QVector<mohr::RodDto> primaryRods;
    for (const auto &node : mohr::document_force_method_nodes(*document_, -2)) primaryNodes.append(node);
    for (const auto &rod : mohr::document_force_method_rods(*document_)) primaryRods.append(rod);
    for (int index = 10; index < 13; ++index)
      setGeometry(views_[index], primaryNodes, primaryRods);
    setGeometry(views_[13], schemeNodes, schemeRods);
    auto visualPrimaryNodes = primaryNodes;
    for (int index = 0; index < visualPrimaryNodes.size(); ++index) {
      int duplicate = 0;
      for (int earlier = 0; earlier < index; ++earlier)
        if (std::abs(primaryNodes[index].x - primaryNodes[earlier].x) < 1e-10
            && std::abs(primaryNodes[index].y - primaryNodes[earlier].y) < 1e-10)
          ++duplicate;
      if (duplicate) {
        visualPrimaryNodes[index].x += duplicate * 0.13;
        visualPrimaryNodes[index].y += duplicate * 0.13;
      }
    }
    setGeometry(views_[10], visualPrimaryNodes, primaryRods);
    setGeometry(forceUnitSchemeView_, visualPrimaryNodes, primaryRods);
    views_[10]->setLoads(visualPrimaryNodes, primaryRods);
    QVector<mohr::PointLoadDto> primaryPointLoads;
    for (const auto &load : mohr::document_force_method_point_loads(*document_))
      primaryPointLoads.append(load);
    views_[10]->setPointLoads(primaryPointLoads);
    QVector<mohr::ReactionDto> primaryReactions;
    for (const auto &reaction : mohr::document_force_method_reactions(*document_, 0, 0))
      primaryReactions.append(reaction);
    views_[10]->setReactions(primaryReactions, reactionActual_, displayDecimals_);
    const int unit = std::max(0, forceUnitChoice_->currentIndex());
    const bool summedUnits = unit == forceUnitChoice_->count() - 1;
    QVector<mohr::NodeDto> unitNodes;
    for (const auto &node : mohr::document_force_method_nodes(
           *document_, summedUnits ? -3 : unit)) unitNodes.append(node);
    auto unitRods = primaryRods;
    for (auto &rod : unitRods) rod.qx = rod.qy = 0.0;
    forceUnitSchemeView_->setLoads(unitNodes, unitRods);
    QVector<mohr::ReactionDto> unitReactions;
    for (const auto &reaction : mohr::document_force_method_reactions(
           *document_, summedUnits ? 7 : 1, summedUnits ? 0 : unit))
      unitReactions.append(reaction);
    forceUnitSchemeView_->setReactions(unitReactions, reactionActual_, displayDecimals_);
    views_[12]->setLoads({}, {});
    for (const auto &[viewIndex, stage, field] : {
      std::tuple{11, 0, forceLoadDiagramChoice_->currentIndex()},
      std::tuple{12, summedUnits ? 7 : 1, forceDiagramChoice_->currentIndex()},
      std::tuple{13, forceFinalComponentChoice_->currentData().toInt(),
                 forceFinalDiagramChoice_->currentIndex()}}) {
      QVector<mohr::CurvePointDto> curve;
      for (const auto &point : mohr::document_force_method_curve(
             *document_, stage, summedUnits && stage == 7 ? 0 : unit, field))
        curve.append(point);
      auto *view = views_[viewIndex];
      view->setDiagramPositiveAlongLocalY(field != 0);
      view->setDiagram(curve, summedUnits && stage == 7
        ? QStringList{"ΣMᵢ", "ΣNᵢ", "ΣQᵢ"}.value(field)
        : QStringList{"M", "N", "Q"}.value(field),
        colors_.diagrams, displayDecimals_);
    }
    const int contributionIndex = forceContributionUnitChoice_->currentData().toInt();
    if (forceContributionUnitChoice_->currentIndex() >= 0) {
      setGeometry(forceContributionView_, schemeNodes, schemeRods);
      const int stage = forceContributionComponentChoice_->currentData().toInt();
      QVector<mohr::CurvePointDto> curve;
      for (const auto &point : mohr::document_force_method_curve(
             *document_, stage, contributionIndex, 0))
        curve.append(point);
      forceContributionView_->setDiagramPositiveAlongLocalY(false);
      forceContributionView_->setDiagram(curve,
        tr("M%1X%1").arg(equationSubscript(contributionIndex + 1)),
        colors_.diagrams, displayDecimals_);
      const double value = mohr::document_force_method_redundant_component(
        *document_, stage, contributionIndex);
      forceContributionLabel_->setText(
        forceUnknownExpression(*document_, contributionIndex, displayDecimals_,
                               forceEducational_->isChecked())
        + tr("\nПоказана часть M%1X%1: %2 = %3. %4")
            .arg(equationSubscript(contributionIndex + 1),
                 forceContributionComponentChoice_->currentText(),
                 coefficientFmt(value, displayDecimals_, forceEducational_->isChecked()),
                 qs(mohr::document_force_method_units(*document_)[contributionIndex])));
    }
    setGeometry(forceSumView_, schemeNodes, schemeRods);
    const int sumStage = forceSumComponentChoice_->currentData().toInt();
    forceSumStepChoice_->setItemText(0, sumStage == 4 ? tr("Грузовая Mₚ") : tr("Начало: 0"));
    for (int index = 1; index < forceSumStepChoice_->count(); ++index)
      forceSumStepChoice_->setItemText(index, sumStage == 4
        ? tr("Mₚ + первые %1 вкладов").arg(index)
        : tr("Первые %1 коэффициентов").arg(index));
    const int step = std::max(0, forceSumStepChoice_->currentIndex());
    if (step == forceContributionUnitChoice_->count())
      forceSumView_->setCutRods(QVector<bool>(schemeRods.size(), false));
    QVector<mohr::CurvePointDto> sumCurve;
    for (const auto &point : mohr::document_force_method_curve(*document_, sumStage, step, 0))
      sumCurve.append(point);
    forceSumView_->setDiagramPositiveAlongLocalY(false);
    forceSumView_->setDiagram(sumCurve, sumStage == 4 ? tr("Mₚ + ΣXᵢMᵢ") : tr("ΣXᵢMᵢ: коэффициент"),
                              colors_.diagrams, displayDecimals_);
    QStringList unknowns;
    for (int index = 0; index < forceContributionUnitChoice_->count(); ++index)
      unknowns << forceUnknownExpression(*document_, index, displayDecimals_,
                                          forceEducational_->isChecked());
    forceUnknowns_->setPlainText(unknowns.join(QLatin1Char('\n')));
  } else {
    views_[9]->setReactions({}, reactionActual_, displayDecimals_);
    auto previewNodes = schemeNodes;
    auto previewRods = schemeRods;
    for (int row = 0; row < forceSupportTable_->rowCount(); ++row) {
      const QString id = cell(forceSupportTable_, row, 0);
      auto *primary = qobject_cast<QComboBox *>(forceSupportTable_->cellWidget(row, 2));
      auto *normal = qobject_cast<QDoubleSpinBox *>(forceSupportTable_->cellWidget(row, 3));
      if (!primary || !normal) continue;
      for (auto &node : previewNodes) if (qs(node.id) == id) {
        node.support = primary->currentData().toInt();
        node.normal_deg = normal->value();
        break;
      }
    }
    int displayedCuts = 0;
    for (int row = 0; row < forceHingeTable_->rowCount(); ++row) {
      auto *enabled = qobject_cast<QCheckBox *>(forceHingeTable_->cellWidget(row, 2));
      auto *entry = qobject_cast<QLineEdit *>(forceHingeTable_->cellWidget(row, 3));
      if (!enabled || !enabled->isChecked() || !entry || entry->text().trimmed().isEmpty())
        continue;
      const QString id = cell(forceHingeTable_, row, 0);
      int source = -1;
      for (int i = 0; i < previewNodes.size(); ++i)
        if (qs(previewNodes[i].id) == id) { source = i; break; }
      if (source < 0) continue;
      auto separated = previewNodes[source];
      separated.index = previewNodes.size();
      separated.id = utf8(id + QString("′%1").arg(++displayedCuts));
      separated.x += 0.13 * displayedCuts;
      separated.y += 0.13 * displayedCuts;
      separated.support = 0;
      separated.fx = separated.fy = separated.mz = 0;
      const unsigned int clone = separated.index;
      previewNodes.append(separated);
      const QStringList rodIds = entry->text().split(QRegularExpression("[,;]+"), Qt::SkipEmptyParts);
      for (const QString &raw : rodIds) {
        const QString rodId = raw.trimmed();
        for (auto &rod : previewRods) if (qs(rod.id) == rodId) {
          if (rod.start == static_cast<unsigned int>(source)) rod.start = clone;
          else if (rod.end == static_cast<unsigned int>(source)) rod.end = clone;
          break;
        }
      }
    }
    auto previewPointLoads = pointLoads;
    for (int row = 0; row < forceSectionCutTable_->rowCount(); ++row) {
      auto *checked = qobject_cast<QCheckBox *>(forceSectionCutTable_->cellWidget(row, 2));
      auto *position = qobject_cast<QDoubleSpinBox *>(forceSectionCutTable_->cellWidget(row, 3));
      if (!checked || !checked->isChecked() || !position) continue;
      const QString id = cell(forceSectionCutTable_, row, 0);
      int rodIndex = -1;
      for (int index = 0; index < previewRods.size(); ++index)
        if (qs(previewRods[index].id) == id) { rodIndex = index; break; }
      if (rodIndex < 0) continue;
      const auto rod = previewRods[rodIndex];
      if (rod.start >= static_cast<unsigned int>(previewNodes.size())
          || rod.end >= static_cast<unsigned int>(previewNodes.size())) continue;
      const auto &start = previewNodes[rod.start];
      const auto &end = previewNodes[rod.end];
      const double dx = end.x - start.x, dy = end.y - start.y;
      const double length = std::hypot(dx, dy);
      if (length <= 0.0) continue;
      const double xi = position->value();
      const double x = start.x + xi * dx, y = start.y + xi * dy;
      const double gap = std::min(length * 0.02, 0.12);
      auto left = start;
      left.index = static_cast<std::uint32_t>(previewNodes.size());
      left.id = utf8(id + QString::fromUtf8("·L"));
      left.x = x - gap * dx / length;
      left.y = y - gap * dy / length;
      left.support = 0;
      left.fx = left.fy = left.mz = 0;
      previewNodes.append(left);
      auto right = left;
      right.index = static_cast<std::uint32_t>(previewNodes.size());
      right.id = utf8(id + QString::fromUtf8("·R"));
      right.x = x + gap * dx / length;
      right.y = y + gap * dy / length;
      previewNodes.append(right);
      previewRods[rodIndex].end = left.index;
      previewRods[rodIndex].id = utf8(id + QString::fromUtf8("·1"));
      auto second = rod;
      second.index = static_cast<std::uint32_t>(previewRods.size());
      second.start = right.index;
      second.id = utf8(id + QString::fromUtf8("·2"));
      previewRods.append(second);
      for (auto &load : previewPointLoads) {
        if (load.rod != rod.index) continue;
        if (load.xi < xi) load.xi /= xi;
        else if (load.xi > xi) {
          load.rod = second.index;
          load.xi = (load.xi - xi) / (1.0 - xi);
        }
      }
    }
    setGeometry(views_[10], previewNodes, previewRods);
    views_[10]->setLoads(previewNodes, previewRods);
    views_[10]->setPointLoads(previewPointLoads);
    views_[10]->setReactions({}, reactionActual_, displayDecimals_);
    for (int index = 10; index < 14; ++index) {
      if (index != 10) setGeometry(views_[index], schemeNodes, schemeRods);
      views_[index]->setDiagram({}, QString(), colors_.diagrams, displayDecimals_);
      if (index == 12) views_[index]->setLoads({}, {});
    }
    setGeometry(forceUnitSchemeView_, schemeNodes, schemeRods);
    forceUnitSchemeView_->setLoads({}, {});
    forceUnitSchemeView_->setReactions({}, reactionActual_, displayDecimals_);
    setGeometry(forceSumView_, schemeNodes, schemeRods);
    forceSumView_->setDiagram({}, QString(), colors_.diagrams, displayDecimals_);
    setGeometry(forceContributionView_, schemeNodes, schemeRods);
    forceContributionView_->setDiagram({}, QString(), colors_.diagrams, displayDecimals_);
    forceContributionLabel_->clear();
  }
  for (int index = 9; index < 14; ++index) views_[index]->endUpdate();
  forceUnitSchemeView_->setColors(colors_);
  forceUnitSchemeView_->endUpdate();
  forceSumView_->setColors(colors_);
  forceSumView_->setShowValues(showValues_);
  forceSumView_->endUpdate();
  forceContributionView_->setColors(colors_);
  forceContributionView_->setShowValues(showValues_);
  forceContributionView_->endUpdate();
  refreshForceMethodSumTable();
}
